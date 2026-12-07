import type { PhotosAuthStatus } from "../../types";
import { Button } from "../Button/Button.tsx";
import s from "./PhotosPermissionBanner.module.css";

export function PhotosPermissionBanner({
    status,
    onRequestAccess,
    onOpenSettings,
    onBackToFiles,
}: {
    status: PhotosAuthStatus;
    onRequestAccess: () => void;
    onOpenSettings: () => void;
    onBackToFiles: () => void;
}) {
    const isNotDetermined = status === "not_determined";

    return (
        <div className={s.banner} data-testid="photos-permission-banner">
            <h2 className={s.title}>Apple Photos Access Required</h2>
            <p className={s.desc}>
                {isNotDetermined
                    ? "Grant Darkslide read and write access to browse your Photos library and save non-destructive edits back to Apple Photos."
                    : "Darkslide does not have permission to access Apple Photos. Enable access in System Settings → Privacy & Security → Photos."}
            </p>
            <div className={s.actions}>
                {isNotDetermined ? (
                    <Button onClick={onRequestAccess}>
                        Grant Photos Access
                    </Button>
                ) : (
                    <Button onClick={onOpenSettings}>
                        Open System Settings
                    </Button>
                )}
                <Button onClick={onBackToFiles}>
                    Back to Files
                </Button>
            </div>
        </div>
    );
}
