import type { StoreApi } from "zustand";
import type { AppState } from "../state/appState";
import type { ImageProcessor } from "./ImageProcessor";
import type { ImageEntry } from "../types";
import { hashAdjustmentsHex } from "../utils/adjustmentsHash";
import { debug } from "../utils/debug";
import { Panel } from "../components/constants";
import { setActivePanel } from "./PanelManager";
import { thumbnailRegistry } from "./thumbnailRegistry";
import { filmstripHistory } from "./filmstripHistory";

const inFlightAcquires = new Map<string, Promise<boolean>>();

export function resetPhotosHandlersForTests(): void {
    inFlightAcquires.clear();
}

async function unloadPreviousWorkspace(
    store: StoreApi<AppState>,
    processor: ImageProcessor,
): Promise<void> {
    await filmstripHistory.clear(true);
    const prev = store.getState();
    const staleIds = prev.images.map((img) => img.id);
    if (staleIds.length > 0) {
        try {
            await processor.backend.unload(staleIds);
        } catch (err) {
            debug.error("PhotosHandlers: unload previous workspace failed", err);
        }
    }
    inFlightAcquires.clear();
    thumbnailRegistry.clear();
    store.getState().setRenderedPreview(null, null, null);
    store.getState().setPhotosDownloadProgress(null);
    store.getState().setLivePhotoWarningTarget(null);
}

/**
 * Switch to the Apple Photos workspace (`All Photos`, newest first) straight
 * inside Darkslide's filmstrip & grid, without downloading full-res originals upfront.
 */
export async function openApplePhotos(
    store: StoreApi<AppState>,
    processor: ImageProcessor,
): Promise<number> {
    const backend = processor.backend;
    if (!backend.photosAuthStatus || !backend.photosListAll) {
        store.getState().showToast("Apple Photos integration is unavailable");
        return 0;
    }

    await unloadPreviousWorkspace(store, processor);
    store.getState().setWorkspaceMode("photos");

    let status = await backend.photosAuthStatus();
    if (status === "not_determined" && backend.photosRequestAuth) {
        try {
            status = await backend.photosRequestAuth();
        } catch (err) {
            debug.error("photosRequestAuth failed", err);
            status = "denied";
        }
    }
    store.getState().setPhotosAuthStatus(status);

    if (status !== "authorized" && status !== "limited") {
        store.getState().loadPhotosAssets([]);
        return 0;
    }

    try {
        const assets = await backend.photosListAll();
        store.getState().loadPhotosAssets(assets);
        if (assets.length > 0) {
            setActivePanel(Panel.Filmstrip);
        } else {
            store.getState().showToast("No photos found in Apple Photos library");
        }
        return assets.length;
    } catch (err) {
        debug.error("photosListAll failed", err);
        store.getState().loadPhotosAssets([]);
        store.getState().showToast("Failed to load Apple Photos library");
        return 0;
    }
}

/**
 * Request Apple Photos authorization (used by the inline permission banner)
 * and reload All Photos when granted.
 */
export async function requestApplePhotosPermission(
    store: StoreApi<AppState>,
    processor: ImageProcessor,
): Promise<void> {
    const backend = processor.backend;
    if (!backend.photosRequestAuth) return;
    try {
        const status = await backend.photosRequestAuth();
        store.getState().setPhotosAuthStatus(status);
        if (status === "authorized" || status === "limited") {
            await openApplePhotos(store, processor);
        }
    } catch (err) {
        debug.error("requestApplePhotosPermission failed", err);
        store.getState().showToast("Failed to request Apple Photos access");
    }
}

/**
 * Lazily acquire the full-res PhotoKit editing input for an unacquired Photos
 * asset (downloading from iCloud if needed). Deduplicates concurrent calls for
 * the same image and kicks off ±1 neighbor prefetch on primary acquire.
 */
export async function acquirePhotosAsset(
    entry: ImageEntry,
    store: StoreApi<AppState>,
    processor: ImageProcessor,
    isPrefetch = false,
): Promise<boolean> {
    const assetId = entry.photosAssetId;
    if (!assetId || entry.isAcquired !== false) return true;
    const backend = processor.backend;
    if (!backend.photosAcquireImage) return false;

    const existing = inFlightAcquires.get(entry.id);
    if (existing) return existing;

    const promise = (async () => {
        if (!isPrefetch) {
            store.getState().setPhotosDownloadProgress({
                id: entry.id,
                assetId,
                progress: 0,
            });
        }
        try {
            const acquired = await backend.photosAcquireImage!(entry.id, assetId, isPrefetch);
            store.getState().markImageAcquired(entry.id, acquired);
            if (!isPrefetch) {
                const current = store.getState().photosDownloadProgress;
                if (current?.id === entry.id) {
                    store.getState().setPhotosDownloadProgress(null);
                }
                if (acquired.external_edit) {
                    store.getState().showToast("Edited externally in Photos — starting from latest version");
                }
                // Prefetch ±1 adjacent unacquired Photos assets in the background.
                const { images, activeIndex } = store.getState();
                for (const delta of [1, -1]) {
                    const neighbor = images[activeIndex + delta];
                    if (neighbor && neighbor.photosAssetId && neighbor.isAcquired === false) {
                        void acquirePhotosAsset(neighbor, store, processor, true);
                    }
                }
            }
            return true;
        } catch (err) {
            const msg = String(err);
            if (!isPrefetch) {
                const current = store.getState().photosDownloadProgress;
                if (current?.id === entry.id) {
                    store.getState().setPhotosDownloadProgress(null);
                }
                if (!msg.toLowerCase().includes("cancel")) {
                    debug.error("acquirePhotosAsset failed", err);
                    store.getState().showToast(`Failed to download ${entry.filename} from iCloud`);
                }
            }
            return false;
        } finally {
            inFlightAcquires.delete(entry.id);
        }
    })();

    inFlightAcquires.set(entry.id, promise);
    return promise;
}

/**
 * Open a single temporary image handed off by Photos.app "Edit With -> Darkslide".
 */
export async function openExternalEdit(
    path: string,
    store: StoreApi<AppState>,
    processor: ImageProcessor,
): Promise<boolean> {
    const backend = processor.backend;
    if (!backend.loadExternalEdit) {
        store.getState().showToast("Edit With handoff is unavailable");
        return false;
    }

    await unloadPreviousWorkspace(store, processor);

    try {
        const loaded = await backend.loadExternalEdit(path);
        store.getState().loadExternalEditEntry(loaded);
        setActivePanel(Panel.Adjustments);
        store.getState().showToast("Opened from Apple Photos — press ⌘S to save back");
        return true;
    } catch (err) {
        debug.error("openExternalEdit failed", err);
        store.getState().setWorkspaceMode("files");
        store.getState().showToast("Failed to open Apple Photos Edit With image");
        return false;
    }
}

/**
 * Save the active image back to Apple Photos (`⌘S`), handling both
 * `external_edit` in-place temp overwrite and PhotoKit `PHAssetChangeRequest`.
 */
export async function saveCurrentToPhotos(
    store: StoreApi<AppState>,
    processor: ImageProcessor,
    bypassLivePhotoWarning = false,
): Promise<boolean> {
    const state = store.getState();
    const active = state.images[state.activeIndex];
    if (!active) return false;
    if (state.savingPhotos) return false;

    if (state.workspaceMode === "external_edit") {
        if (!processor.backend.saveExternalEdit) return false;
        state.setSavingPhotos(true);
        try {
            await processor.backend.saveExternalEdit(active.id, active.adjustments);
            store.getState().markImageCommitted(active.id, hashAdjustmentsHex(active.adjustments));
            store.getState().showToast("Saved to Photos");
            return true;
        } catch (err) {
            debug.error("saveExternalEdit failed", err);
            store.getState().showToast("Failed to save to Photos");
            return false;
        } finally {
            store.getState().setSavingPhotos(false);
        }
    }

    if (state.workspaceMode !== "photos" || !active.photosAssetId) {
        return false;
    }

    if (active.isLivePhoto && !state.suppressLivePhotoWarning && !bypassLivePhotoWarning) {
        state.setLivePhotoWarningTarget({ mode: "single", ids: [active.id] });
        return false;
    }

    if (!processor.backend.photosSaveImage) return false;
    state.setSavingPhotos(true);
    try {
        const committedHash = await processor.backend.photosSaveImage(
            active.id,
            active.photosAssetId,
            active.adjustments,
        );
        store.getState().markImageCommitted(active.id, committedHash);
        store.getState().showToast("Saved to Photos");
        return true;
    } catch (err) {
        debug.error("photosSaveImage failed", err);
        store.getState().showToast("Failed to save to Photos");
        return false;
    } finally {
        store.getState().setSavingPhotos(false);
    }
}

/**
 * Batch-save all dirty images in the Apple Photos workspace (`⇧⌘S`).
 */
export async function saveAllToPhotos(
    store: StoreApi<AppState>,
    processor: ImageProcessor,
    bypassLivePhotoWarning = false,
): Promise<boolean> {
    const state = store.getState();
    if (state.savingPhotos) return false;

    if (state.workspaceMode === "external_edit") {
        return saveCurrentToPhotos(store, processor, bypassLivePhotoWarning);
    }
    if (state.workspaceMode !== "photos") return false;

    const dirty = state.images.filter((img) => img.isDirty && img.photosAssetId);
    if (dirty.length === 0) {
        state.showToast("No unsaved Photos edits");
        return false;
    }

    const hasLivePhoto = dirty.some((img) => img.isLivePhoto);
    if (hasLivePhoto && !state.suppressLivePhotoWarning && !bypassLivePhotoWarning) {
        state.setLivePhotoWarningTarget({ mode: "all", ids: dirty.map((img) => img.id) });
        return false;
    }

    if (!processor.backend.photosSaveAll) return false;
    state.setSavingPhotos(true);
    try {
        const results = await processor.backend.photosSaveAll(
            dirty.map((img) => ({
                id: img.id,
                assetId: img.photosAssetId!,
                adjustments: img.adjustments,
            })),
            (done, total) => store.getState().setExportProgress({ done, total }),
        );
        let saved = 0;
        let failed = 0;
        for (const r of results) {
            if (r.committedHash && !r.error) {
                store.getState().markImageCommitted(r.id, r.committedHash);
                saved += 1;
            } else {
                failed += 1;
            }
        }
        if (failed === 0) {
            store.getState().showToast(`Saved ${saved} ${saved === 1 ? "photo" : "photos"} to Apple Photos`);
            return true;
        }
        store.getState().showToast(`Saved ${saved}, ${failed} failed`);
        return false;
    } catch (err) {
        debug.error("photosSaveAll failed", err);
        store.getState().showToast("Failed to save to Apple Photos");
        return false;
    } finally {
        store.getState().setExportProgress(null);
        store.getState().setSavingPhotos(false);
    }
}
