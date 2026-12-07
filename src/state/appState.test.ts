import { beforeEach, describe, expect, it } from "vitest";
import { useAppState } from "./appState.ts";
import type { PixelData } from "../backend/types.ts";
import { DEFAULT_ADJUSTMENTS } from "../types/adjustments.ts";
import { thumbnailRegistry } from "../services/thumbnailRegistry.ts";

function pixelData(): PixelData {
    return { kind: "raw", width: 1, height: 1, data: new Uint8ClampedArray(4) };
}

function image(id: string) {
    return { id, filename: `${id}.jpg`, adjustments: structuredClone(DEFAULT_ADJUSTMENTS) };
}

describe("renderSeq", () => {
    beforeEach(() => {
        useAppState.setState({ renderSeq: 0 });
    });

    it("increments when a preview render completes", () => {
        const before = useAppState.getState().renderSeq;
        useAppState.getState().setRenderedPreview(pixelData(), null, "a");
        expect(useAppState.getState().renderSeq).toBe(before + 1);
    });

    it("does not increment when the preview is cleared", () => {
        const before = useAppState.getState().renderSeq;
        useAppState.getState().setRenderedPreview(null, null);
        expect(useAppState.getState().renderSeq).toBe(before);
    });
});

describe("session slice", () => {
    beforeEach(() => {
        useAppState.setState({
            images: [],
            selectedIds: new Set(),
            activeIndex: 0,
            sessionId: null,
            sessions: [],
            showSessions: false,
        });
    });

    it("sets and clears the active session", () => {
        useAppState.getState().setSession(3);
        expect(useAppState.getState().sessionId).toBe(3);
        useAppState.getState().setSession(null);
        expect(useAppState.getState().sessionId).toBeNull();
    });

    it("stores session summaries and toggles the palette flag", () => {
        const sessions = [{ id: 1, name: "a", image_count: 2, updated_at: "t" }];
        useAppState.getState().setSessions(sessions);
        expect(useAppState.getState().sessions).toEqual(sessions);
        useAppState.getState().setShowSessions(true);
        expect(useAppState.getState().showSessions).toBe(true);
    });

    it("selectAll selects every loaded image", () => {
        useAppState.setState({ images: [image("a"), image("b")], selectedIds: new Set() });
        useAppState.getState().selectAll();
        expect([...useAppState.getState().selectedIds].sort()).toEqual(["a", "b"]);
    });

    it("clears sessionId when the last image is deleted", () => {
        useAppState.setState({ sessionId: 9, images: [image("a")], selectedIds: new Set(["a"]) });
        useAppState.getState().deleteImages(new Set(["a"]));
        expect(useAppState.getState().sessionId).toBeNull();
    });

    it("drops thumbnails for deleted images only", () => {
        const data = { kind: "raw" as const, width: 1, height: 1, data: new Uint8ClampedArray(4) };
        thumbnailRegistry.clear();
        thumbnailRegistry.set("a", { data, quality: "hq" });
        thumbnailRegistry.set("b", { data, quality: "hq" });
        useAppState.setState({ images: [image("a"), image("b")], selectedIds: new Set() });

        useAppState.getState().deleteImages(new Set(["a"]));

        expect(thumbnailRegistry.has("a")).toBe(false);
        expect(thumbnailRegistry.has("b")).toBe(true);
    });
});

describe("workspaceMode and Photos dirty tracking", () => {
    beforeEach(() => {
        useAppState.setState({
            workspaceMode: "files",
            images: [],
            activeIndex: 0,
            selectedIds: new Set(),
            sessionId: null,
            photosAuthStatus: null,
            photosDownloadProgress: null,
            livePhotoWarningTarget: null,
            suppressLivePhotoWarning: false,
            savingPhotos: false,
        });
    });

    it("guards deleteImages when workspaceMode is photos or external_edit", () => {
        useAppState.getState().loadPhotosAssets([
            {
                id: "11111111-1111-1111-1111-111111111111",
                asset_id: "ASSET-1/L0/001",
                filename: "IMG_1.JPG",
                created_at: 100,
                width: 100,
                height: 100,
                is_live_photo: false,
                adjustments: null,
                committed_hash: null,
                is_dirty: false,
            },
        ]);
        useAppState.getState().deleteImages(new Set(["11111111-1111-1111-1111-111111111111"]));
        expect(useAppState.getState().images).toHaveLength(1);
    });

    it("tracks isDirty on edits and clears on markImageCommitted", () => {
        const id = "22222222-2222-2222-2222-222222222222";
        useAppState.getState().loadPhotosAssets([
            {
                id,
                asset_id: "ASSET-2/L0/001",
                filename: "IMG_2.JPG",
                created_at: 200,
                width: 100,
                height: 100,
                is_live_photo: true,
                adjustments: null,
                committed_hash: null,
                is_dirty: false,
            },
        ]);
        expect(useAppState.getState().images[0]!.isDirty).toBe(false);

        useAppState.getState().updateImage(id, (img) => {
            img.adjustments.light.exposure = 0.3;
            img.adjustments.color.temperature = 15;
            img.adjustments.geometry.straighten = -1.5;
        });
        expect(useAppState.getState().images[0]!.isDirty).toBe(true);

        useAppState.getState().markImageCommitted(id, "761b8921");
        expect(useAppState.getState().images[0]!.isDirty).toBe(false);

        useAppState.getState().updateImage(id, (img) => {
            img.adjustments.light.contrast = 10;
        });
        expect(useAppState.getState().images[0]!.isDirty).toBe(true);
    });
});
