import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppState } from "../state/appState";
import { ImageProcessor } from "./ImageProcessor";
import type { ProcessingBackend } from "../backend";
import { DEFAULT_ADJUSTMENTS } from "../types/adjustments";
import {
    acquirePhotosAsset,
    openApplePhotos,
    openExternalEdit,
    resetPhotosHandlersForTests,
    saveAllToPhotos,
    saveCurrentToPhotos,
} from "./PhotosHandlers";

function makeBackend(overrides: Partial<ProcessingBackend> = {}): ProcessingBackend {
    return {
        import: vi.fn(async () => null),
        export: vi.fn(async () => {}),
        renderPreview: vi.fn(),
        renderThumbnail: vi.fn(),
        renderThumbnails: vi.fn(async () => []),
        autoWhiteBalance: vi.fn(async () => ({ temperature: 0, tint: 0 })),
        unload: vi.fn(async () => {}),
        clearAllAdjustments: vi.fn(async () => {}),
        loadExternalEdit: vi.fn(async () => ({
            id: "ext-uuid-1",
            filename: "IMG_999.JPG",
            adjustments: structuredClone(DEFAULT_ADJUSTMENTS),
        })),
        saveExternalEdit: vi.fn(async () => {}),
        photosAuthStatus: vi.fn(async () => "authorized" as const),
        photosRequestAuth: vi.fn(async () => "authorized" as const),
        photosListAll: vi.fn(async () => [
            {
                id: "11111111-1111-1111-1111-111111111111",
                asset_id: "ASSET-1/L0/001",
                filename: "IMG_001.JPG",
                created_at: 200,
                width: 4000,
                height: 3000,
                is_live_photo: false,
                adjustments: null,
                committed_hash: null,
                is_dirty: false,
            },
            {
                id: "22222222-2222-2222-2222-222222222222",
                asset_id: "ASSET-2/L0/001",
                filename: "IMG_002.HEIC",
                created_at: 100,
                width: 4000,
                height: 3000,
                is_live_photo: true,
                adjustments: null,
                committed_hash: null,
                is_dirty: false,
            },
        ]),
        photosAcquireImage: vi.fn(async (id, assetId) => ({
            id,
            asset_id: assetId,
            adjustments: structuredClone(DEFAULT_ADJUSTMENTS),
            committed_hash: null,
            external_edit: false,
            is_live_photo: assetId.includes("2"),
            is_dirty: false,
        })),
        photosSaveImage: vi.fn(async () => "761b8921"),
        photosSaveAll: vi.fn(async (items: { id: string; assetId: string }[], onProgress: (d: number, t: number) => void) => {
            onProgress(items.length, items.length);
            return items.map((i) => ({
                id: i.id,
                assetId: i.assetId,
                committedHash: "761b8921",
                error: null,
            }));
        }),
        ...overrides,
    };
}

describe("PhotosHandlers", () => {
    beforeEach(() => {
        resetPhotosHandlersForTests();
        useAppState.setState({
            workspaceMode: "files",
            images: [],
            activeIndex: 0,
            selectedIds: new Set(),
            sessionId: 7,
            photosAuthStatus: null,
            photosDownloadProgress: null,
            livePhotoWarningTarget: null,
            suppressLivePhotoWarning: false,
            savingPhotos: false,
            toastMessage: "",
        });
    });

    it("opens Apple Photos All Photos into photos workspace without downloading full-res", async () => {
        const backend = makeBackend();
        const processor = new ImageProcessor(backend);

        const count = await openApplePhotos(useAppState, processor);
        expect(count).toBe(2);
        const s = useAppState.getState();
        expect(s.workspaceMode).toBe("photos");
        expect(s.sessionId).toBeNull();
        expect(s.images).toHaveLength(2);
        expect(s.images[0]!.isAcquired).toBe(false);
        expect(backend.photosAcquireImage).not.toHaveBeenCalled();
    });

    it("handles denied permission gracefully without listing assets", async () => {
        const backend = makeBackend({
            photosAuthStatus: vi.fn(async () => "denied" as const),
        });
        const processor = new ImageProcessor(backend);

        const count = await openApplePhotos(useAppState, processor);
        expect(count).toBe(0);
        expect(useAppState.getState().workspaceMode).toBe("photos");
        expect(useAppState.getState().photosAuthStatus).toBe("denied");
        expect(backend.photosListAll).not.toHaveBeenCalled();
    });

    it("acquires asset lazily, shows external-edit toast, and prefetches adjacent asset", async () => {
        const backend = makeBackend({
            photosAcquireImage: vi.fn(async (id, assetId) => ({
                id,
                asset_id: assetId,
                adjustments: structuredClone(DEFAULT_ADJUSTMENTS),
                committed_hash: null,
                external_edit: assetId === "ASSET-1/L0/001",
                is_live_photo: false,
                is_dirty: false,
            })),
        });
        const processor = new ImageProcessor(backend);
        await openApplePhotos(useAppState, processor);

        const ok = await acquirePhotosAsset(useAppState.getState().images[0]!, useAppState, processor);
        expect(ok).toBe(true);
        expect(useAppState.getState().images[0]!.isAcquired).toBe(true);
        expect(useAppState.getState().toastMessage).toContain("Edited externally in Photos");
        // Adjacent neighbor prefetch triggered
        expect(backend.photosAcquireImage).toHaveBeenCalledWith(
            "22222222-2222-2222-2222-222222222222",
            "ASSET-2/L0/001",
            true,
        );
    });

    it("opens and saves Edit With external handoff without touching PhotoKit", async () => {
        const backend = makeBackend();
        const processor = new ImageProcessor(backend);

        const opened = await openExternalEdit("/Users/a/Library/Containers/com.apple.Photos/Data/tmp/a.jpg", useAppState, processor);
        expect(opened).toBe(true);
        expect(useAppState.getState().workspaceMode).toBe("external_edit");
        expect(useAppState.getState().images).toHaveLength(1);

        const saved = await saveCurrentToPhotos(useAppState, processor);
        expect(saved).toBe(true);
        expect(backend.saveExternalEdit).toHaveBeenCalledWith("ext-uuid-1", expect.anything());
        expect(useAppState.getState().toastMessage).toBe("Saved to Photos");
    });

    it("gates saving a Live Photo behind livePhotoWarningTarget until confirmed", async () => {
        const backend = makeBackend();
        const processor = new ImageProcessor(backend);
        await openApplePhotos(useAppState, processor);

        useAppState.getState().setActiveImage(1);
        useAppState.getState().updateImage("22222222-2222-2222-2222-222222222222", (img) => {
            img.adjustments.light.exposure = 0.3;
            img.adjustments.color.temperature = 15;
            img.adjustments.geometry.straighten = -1.5;
        });

        const firstTry = await saveCurrentToPhotos(useAppState, processor);
        expect(firstTry).toBe(false);
        expect(useAppState.getState().livePhotoWarningTarget).toEqual({
            mode: "single",
            ids: ["22222222-2222-2222-2222-222222222222"],
        });
        expect(backend.photosSaveImage).not.toHaveBeenCalled();

        // Bypass after user confirmation
        const confirmed = await saveCurrentToPhotos(useAppState, processor, true);
        expect(confirmed).toBe(true);
        expect(backend.photosSaveImage).toHaveBeenCalledTimes(1);
        expect(useAppState.getState().images[1]!.isDirty).toBe(false);
    });

    it("batch-saves dirty photos via saveAllToPhotos", async () => {
        const backend = makeBackend();
        const processor = new ImageProcessor(backend);
        await openApplePhotos(useAppState, processor);

        useAppState.getState().updateImage("11111111-1111-1111-1111-111111111111", (img) => {
            img.adjustments.light.exposure = 0.3;
            img.adjustments.color.temperature = 15;
            img.adjustments.geometry.straighten = -1.5;
        });

        const ok = await saveAllToPhotos(useAppState, processor);
        expect(ok).toBe(true);
        expect(backend.photosSaveAll).toHaveBeenCalledTimes(1);
        expect(useAppState.getState().images[0]!.isDirty).toBe(false);
    });
});
