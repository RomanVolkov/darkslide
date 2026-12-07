import { render, screen, fireEvent } from "@testing-library/preact";
import { describe, expect, it, vi } from "vitest";
import { PhotosPermissionBanner } from "./PhotosPermissionBanner.tsx";

describe("PhotosPermissionBanner", () => {
    it("shows Grant Photos Access button when status is not_determined", () => {
        const onRequest = vi.fn();
        const onSettings = vi.fn();
        const onBack = vi.fn();
        render(
            <PhotosPermissionBanner
                status="not_determined"
                onRequestAccess={onRequest}
                onOpenSettings={onSettings}
                onBackToFiles={onBack}
            />,
        );

        fireEvent.click(screen.getByText("Grant Photos Access"));
        expect(onRequest).toHaveBeenCalledTimes(1);
        expect(screen.queryByText("Open System Settings")).toBeNull();

        fireEvent.click(screen.getByText("Back to Files"));
        expect(onBack).toHaveBeenCalledTimes(1);
    });

    it("shows Open System Settings button when status is denied or restricted", () => {
        const onSettings = vi.fn();
        render(
            <PhotosPermissionBanner
                status="denied"
                onRequestAccess={vi.fn()}
                onOpenSettings={onSettings}
                onBackToFiles={vi.fn()}
            />,
        );

        expect(screen.queryByText("Grant Photos Access")).toBeNull();
        fireEvent.click(screen.getByText("Open System Settings"));
        expect(onSettings).toHaveBeenCalledTimes(1);
    });
});
