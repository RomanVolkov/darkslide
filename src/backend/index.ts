import { PngCompression } from "../components/types";
import type { PixelData, Histogram, Adjustments, LoadedImage } from "./types";
import type {
    SessionSummary,
    CreateSessionResult,
    PhotosAuthStatus,
    PhotosAssetMeta,
    AcquiredPhotosImage,
    PhotosSaveResult,
} from "../types";
import { ImageFormat } from "../components/types";

export interface RenderPreviewResult {
    data: PixelData,
    histogram: Histogram,
}

export interface AutoWbResult {
    temperature: number;
    tint: number;
}

export interface ProcessingBackend {
    /** Loads images from the given paths; opens a file dialog when paths is null. */
    import: (paths: string[] | null, onProgress: (done: number, total: number) => void) => Promise<LoadedImage[] | null>;
    /** Pick a folder and export each image with the given format/quality settings. */
    export: (
        images: { id: string, filename: string, adj: Adjustments }[],
        type: ImageFormat,
        quality: number | null,
        pngCompression: PngCompression | null,
        onProgress: (done: number, total: number) => void,
    ) => Promise<void>;
    /** Render a preview of the image with current adjustments. */
    renderPreview: (id: string, adj: Adjustments) => Promise<RenderPreviewResult>;
    /** Render a thumbnail of the image with current adjustments. */
    renderThumbnail: (id: string, adj: Adjustments) => Promise<PixelData>;
    /** Render multiple thumbnails in a single IPC call. */
    renderThumbnails: (items: { id: string; adj: Adjustments; quality?: "fast" | "hq"; maxDim?: number }[]) => Promise<PixelData[]>;
    /** Estimate auto white-balance offsets from the ungraded base image. */
    autoWhiteBalance: (id: string, adj: Adjustments) => Promise<AutoWbResult>;
    /** Drop images from the backend's in-memory cache. */
    unload: (ids: string[], sessionId?: number | null) => Promise<void>;
    clearAllAdjustments: () => Promise<void>;
    /** Open the native image picker and return absolute paths (null if cancelled). */
    pickImages?: () => Promise<string[] | null>;
    /** Create a session for the given paths; null in scenario mode. Reuses matching existing session. */
    createSession?: (paths: string[]) => Promise<CreateSessionResult | null>;
    /** List sessions, most recently updated first. */
    listSessions?: () => Promise<SessionSummary[]>;
    /** Session paths in load order (bumps recency). */
    getSessionPaths?: (id: number) => Promise<string[]>;
    /** Rename a session. */
    renameSession?: (id: number, name: string) => Promise<void>;
    /** Delete a session. */
    deleteSession?: (id: number) => Promise<void>;
    /** Load a single ephemeral image handed off by Apple Photos "Edit With". */
    loadExternalEdit?: (path: string) => Promise<LoadedImage>;
    /** Overwrite an Apple Photos "Edit With" temp file in place. */
    saveExternalEdit?: (id: string, adj: Adjustments) => Promise<void>;
    /** Query macOS Apple Photos authorization status without prompting. */
    photosAuthStatus?: () => Promise<PhotosAuthStatus>;
    /** Request macOS Apple Photos read-write authorization. */
    photosRequestAuth?: () => Promise<PhotosAuthStatus>;
    /** Open macOS System Settings -> Privacy -> Photos. */
    photosOpenPrivacySettings?: () => Promise<void>;
    /** List all image assets in Apple Photos merged with local SQLite edit state. */
    photosListAll?: () => Promise<PhotosAssetMeta[]>;
    /** Fetch PhotoKit thumbnails for visible asset IDs in a single binary IPC batch. */
    photosFetchThumbnails?: (assetIds: string[], maxDim: number) => Promise<Map<string, PixelData | null>>;
    /** Cancel in-flight PhotoKit thumbnail requests for asset IDs that left the viewport. */
    photosCancelThumbnails?: (assetIds: string[]) => Promise<void>;
    /** Acquire full-res PhotoKit editing input (downloading from iCloud if needed). */
    photosAcquireImage?: (id: string, assetId: string, isPrefetch?: boolean) => Promise<AcquiredPhotosImage>;
    /** Cancel an in-flight PhotoKit editing input download. */
    photosCancelAcquire?: (assetId: string) => Promise<void>;
    /** Render and commit edits back to Apple Photos; returns the new committed hash. */
    photosSaveImage?: (id: string, assetId: string, adj: Adjustments) => Promise<string>;
    /** Batch-render and commit dirty edits back to Apple Photos. */
    photosSaveAll?: (
        items: { id: string; assetId: string; adjustments: Adjustments }[],
        onProgress: (done: number, total: number) => void,
    ) => Promise<PhotosSaveResult[]>;
}

let _backend: ProcessingBackend | null = null;

export async function getBackend(): Promise<ProcessingBackend> {
    if (_backend) return _backend;
    const { backend } = await import("./tauri");
    _backend = backend;
    return _backend;
}
