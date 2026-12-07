import { useEffect, useState } from "react";
import m from "../modal.module.css";
import s from "./LivePhotoWarningModal.module.css";
import { Button } from "../Button/Button.tsx";
import { Key } from "../constants/index.ts";
import {
    NormalizedKeyEvent,
    KeyboardEventType,
    keyboardManager,
    RegistrationID,
} from "../../services/KeyboardManager.ts";

export function LivePhotoWarningModal({
    count,
    onConfirm,
    onClose,
}: {
    count: number;
    onConfirm: (suppressForSession: boolean) => void;
    onClose: () => void;
}) {
    const [suppress, setSuppress] = useState(false);

    useEffect(() => {
        keyboardManager.register(
            RegistrationID.livePhotoWarning,
            (e: NormalizedKeyEvent) => {
                if (e.type !== KeyboardEventType.down) return false;
                if (e.key === Key.Enter) {
                    onConfirm(suppress);
                    return true;
                }
                if (e.key === Key.Escape) {
                    onClose();
                    return true;
                }
                return true;
            },
            true,
        );
        keyboardManager.setActive(RegistrationID.livePhotoWarning);
        return () => {
            keyboardManager.unregister(RegistrationID.livePhotoWarning);
        };
    }, [onConfirm, onClose, suppress]);

    return (
        <div className={m.overlay} onClick={onClose} data-testid="live-photo-warning-modal">
            <div
                className={m.modal}
                onClick={(e) => e.stopPropagation()}
                style={{ minWidth: 460, maxWidth: 540 }}
            >
                <h1 className={m.title}>Save Live Photo as Still?</h1>
                <div className={s.warningBox}>
                    <p className={s.warningText}>
                        {count > 1
                            ? "This batch includes Live Photos. Saving from Darkslide stores a still image in Apple Photos (you can restore Live Photo motion anytime via Revert to Original in Photos)."
                            : "Saving a Live Photo from Darkslide stores a still image in Apple Photos (you can restore Live Photo motion anytime via Revert to Original in Photos)."}
                    </p>
                </div>
                <label className={s.checkboxRow}>
                    <input
                        type="checkbox"
                        className={s.checkbox}
                        checked={suppress}
                        onChange={(e) => setSuppress((e.target as HTMLInputElement).checked)}
                        data-testid="live-photo-suppress-checkbox"
                    />
                    <span>Don&apos;t ask again this session</span>
                </label>
                <div className={s.actions}>
                    <Button onClick={onClose}>Cancel (Esc)</Button>
                    <Button onClick={() => onConfirm(suppress)}>Save to Photos (Enter)</Button>
                </div>
            </div>
        </div>
    );
}
