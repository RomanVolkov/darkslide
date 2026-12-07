import type { Adjustments } from "../backend/types.ts";

export type AdjustmentKey =
    | "exposure"
    | "contrast"
    | "highlights"
    | "shadows"
    | "whites"
    | "blacks"
    | "brightness"
    | "temperature"
    | "tint"
    | "hue"
    | "saturation"
    | "vibrance"
    | "texture"
    | "clarity"
    | "black_point"
    | "sharpen_amount"
    | "sharpen_radius"
    | "grain_amount"
    | "grain_size"
    | "grain_roughness"
    | "denoise_strength"
    | "denoise_preserve"
    | "straighten"
    | "zoom"
    | "crop_x"
    | "crop_y"
    | "distortion"
    | "perspective_v"
    | "perspective_h"
    | "lut_intensity";

export type ImageID = string;

export type WorkspaceMode = "files" | "photos" | "external_edit";

export type PhotosAuthStatus =
    | "not_determined"
    | "authorized"
    | "limited"
    | "denied"
    | "restricted";

export interface PhotosAssetMeta {
    id: ImageID;
    asset_id: string;
    filename: string;
    created_at: number;
    width: number;
    height: number;
    is_live_photo: boolean;
    adjustments: Adjustments | null;
    committed_hash: string | null;
    is_dirty: boolean;
}

export interface AcquiredPhotosImage {
    id: ImageID;
    asset_id: string;
    adjustments: Adjustments;
    committed_hash: string | null;
    external_edit: boolean;
    is_live_photo: boolean;
    is_dirty: boolean;
}

export interface PhotosSaveResult {
    id: ImageID;
    assetId: string;
    committedHash: string | null;
    error: string | null;
}

export interface ImageEntry {
    id: ImageID;
    filename: string;
    adjustments: Adjustments;
    /** Apple Photos PHAsset.localIdentifier when workspaceMode === "photos". */
    photosAssetId?: string;
    isLivePhoto?: boolean;
    /** False until full-res editing input has been acquired for a Photos asset. */
    isAcquired?: boolean;
    /** Canonical 8-char FNV-1a hex hash of the last adjustments committed to Photos. */
    committedHash?: string | null;
    /** True when local edits differ from what is committed to Apple Photos. */
    isDirty?: boolean;
}

export interface SessionSummary {
    id: number;
    name: string;
    image_count: number;
    updated_at: string;
}

export interface CreateSessionResult {
    id: number;
    name: string;
    is_existing: boolean;
}
