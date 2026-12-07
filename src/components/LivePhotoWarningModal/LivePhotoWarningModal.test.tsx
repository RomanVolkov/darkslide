import { render, screen, fireEvent } from "@testing-library/preact";
import { describe, expect, it, vi } from "vitest";
import { LivePhotoWarningModal } from "./LivePhotoWarningModal.tsx";
import { keyboardManager } from "../../services/KeyboardManager.ts";

describe("LivePhotoWarningModal", () => {
    it("confirms with checkbox state on button click or Enter and cancels on Esc", () => {
        const onConfirm = vi.fn();
        const onClose = vi.fn();
        render(<LivePhotoWarningModal count={1} onConfirm={onConfirm} onClose={onClose} />);

        fireEvent.click(screen.getByTestId("live-photo-suppress-checkbox"));
        keyboardManager.dispatch(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
        expect(onConfirm).toHaveBeenCalledWith(true);

        keyboardManager.dispatch(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("renders batch copy when count > 1", () => {
        render(<LivePhotoWarningModal count={3} onConfirm={vi.fn()} onClose={vi.fn()} />);
        expect(screen.getByText(/This batch includes Live Photos/)).toBeInTheDocument();
    });
});
