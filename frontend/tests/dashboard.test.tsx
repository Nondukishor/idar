// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
	render,
	screen,
	fireEvent,
	cleanup,
	within,
} from "@testing-library/react";
import { App } from "../src/App";
import { invoke } from "@tauri-apps/api/core";

vi.mock("@tauri-apps/api/core", () => ({
	isTauri: () => true,
	invoke: vi.fn(),
}));
const ipc = vi.mocked(invoke);
const base = {
	windows: true,
	startup: false,
	version: "0.1.0",
	cameraActive: false,
	armed: false,
	local: { consent: false, profile: "balanced", retentionDays: 30, events: [] },
};
const button = (name: string) => screen.getByRole("button", { name });
beforeEach(() => {
	window.scrollTo = vi.fn();
	HTMLDialogElement.prototype.showModal = function () {
		this.open = true;
	};
	HTMLDialogElement.prototype.close = function () {
		this.open = false;
	};
	ipc.mockReset().mockResolvedValue(base);
});
afterEach(cleanup);

it("requires explicit consent and stops after verification", async () => {
	render(<App />);
	fireEvent.click(await screen.findByText("Start setup"));
	expect(button("Continue").disabled).toBe(true);
	fireEvent.click(screen.getByRole("checkbox"));
	expect(ipc).toHaveBeenCalledTimes(1);
	fireEvent.click(button("Continue"));
	await screen.findByText("Review consent");
	expect(ipc).toHaveBeenCalledWith("set_consent", { enabled: true });
	fireEvent.click(button("Verify with Windows"));
	await screen.findByText("Enrollment is unavailable");
	expect(ipc.mock.calls.map(([name]) => name)).toEqual([
		"get_status",
		"set_consent",
		"get_status",
		"test_verification",
		"get_status",
	]);
});
it("keeps simulation separate from manual locking", async () => {
	render(<App />);
	await screen.findByText("Protection is off");
	ipc.mockResolvedValueOnce(1500);
	fireEvent.click(button("Run simulation"));
	await screen.findByText(/Simulation passed/);
	fireEvent.click(button("Lock now"));
	fireEvent.click(button("Cancel"));
	expect(ipc.mock.calls.some(([cmd]) => cmd === "lock_now")).toBe(false);
	fireEvent.click(button("Lock now"));
	fireEvent.click(
		within(screen.getByRole("dialog")).getByRole("button", {
			name: "Lock now",
		}),
	);
	await screen.findByText(/Request sent to Windows/);
	expect(ipc.mock.calls.filter(([cmd]) => cmd === "lock_now")).toHaveLength(1);
});
it("keeps the current profile after authorization fails", async () => {
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	ipc.mockRejectedValueOnce("Verification denied");
	fireEvent.click(screen.getByText(/Strict ·/));
	await screen.findByText("Verification denied");
	expect(
		screen
			.getByText(/Balanced ·/)
			.closest("button")
			?.getAttribute("aria-pressed"),
	).toBe("true");
});
it("does not offer Windows actions on unsupported hosts", async () => {
	ipc.mockResolvedValue({ ...base, windows: false, startup: null });
	render(<App />);
	await screen.findByText("Protection is off");
	expect(screen.queryByText("Lock now")).toBeNull();
	fireEvent.click(button("Settings"));
	expect(screen.getByRole("switch").disabled).toBe(true);
});

it("does not clear history on cancel or failed verification", async () => {
	ipc.mockResolvedValue({
		...base,
		local: { ...base.local, events: [{ at: 1700000000, code: "opened" }] },
	});
	render(<App />);
	fireEvent.click(await screen.findByText("View all"));
	fireEvent.click(button("Clear"));
	fireEvent.click(button("Cancel"));
	expect(ipc).toHaveBeenCalledTimes(1);
	ipc.mockRejectedValueOnce("Verification denied");
	fireEvent.click(button("Clear"));
	fireEvent.click(button("Clear activity"));
	await screen.findByText("Verification denied");
	expect(screen.getByText("FaceSentinel opened")).toBeTruthy();
});

it("keeps unavailable liveness explicit in Diagnostics", async () => {
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Diagnostics"));
	expect(
		screen.getByText("Passive liveness").nextElementSibling?.textContent,
	).toBe("Unavailable in this build");
});
