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
	Channel: class {
		onmessage: unknown;
		constructor(onmessage?: unknown) {
			this.onmessage = onmessage;
		}
	},
}));
const ipc = vi.mocked(invoke);
const base = {
	windows: true,
	startup: false,
	version: "0.1.0",
	cameraActive: false,
	armed: false,
	meetingSeconds: 0,
	local: {
		shield: { apps: [], confirmMs: 300, restoreMs: 1000 },
		consent: false,
		profile: "balanced",
		retentionDays: 30,
		events: [],
	},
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

it("requires explicit consent and verification before Windows enrollment", async () => {
	const report = {
		supported: true,
		enrolled: false,
		modelDir: "C:\\models",
		missing: [],
		phase: "idle",
		samples: 0,
		target: 7,
		hint: null,
	};
	ipc.mockImplementation(async (name: string) =>
		name === "enrollment_status" ? report : base,
	);
	render(<App />);
	fireEvent.click(await screen.findByText("Start setup"));
	expect(button("Continue").disabled).toBe(true);
	fireEvent.click(screen.getByRole("checkbox"));
	expect(ipc).toHaveBeenCalledTimes(1);
	fireEvent.click(button("Continue"));
	await screen.findByText("Review consent");
	expect(ipc).toHaveBeenCalledWith("set_consent", { enabled: true });
	fireEvent.click(button("Verify with Windows"));
	await screen.findByText("Enroll your face");
	expect(
		screen.getByText(/verify with Windows Hello or your PIN/),
	).toBeTruthy();
	// Nothing touches the camera until the owner starts enrollment.
	expect(ipc.mock.calls.map(([name]) => name)).toEqual([
		"get_status",
		"set_consent",
		"get_status",
		"test_verification",
		"get_status",
		"enrollment_status",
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
it("lets the owner choose a lock delay and return to the default", async () => {
	let lockDelayMs: number | null = null;
	ipc.mockImplementation(
		async (name: string, args?: { delayMs: number | null }) => {
			if (name === "set_lock_delay") lockDelayMs = args?.delayMs ?? null;
			return name === "get_status"
				? { ...base, local: { ...base.local, lockDelayMs } }
				: null;
		},
	);
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	const radio = (name: string) => screen.getByRole("radio", { name });
	expect((radio("1.5 s, profile default") as HTMLInputElement).checked).toBe(
		true,
	);
	fireEvent.click(radio("10 s"));
	await screen.findByText(/Lock delay set to 10 s/);
	expect(ipc).toHaveBeenCalledWith("set_lock_delay", { delayMs: 10_000 });
	expect((radio("10 s") as HTMLInputElement).checked).toBe(true);
	// Picking the profile default stores no choice, so it follows the profile.
	fireEvent.click(radio("1.5 s, profile default"));
	await screen.findByText(/Lock delay set to 1.5 s/);
	expect(ipc).toHaveBeenCalledWith("set_lock_delay", { delayMs: null });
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
	expect(screen.getByText("IDAR opened")).toBeTruthy();
});

it("shows why a lock was requested in the activity list", async () => {
	ipc.mockResolvedValue({
		...base,
		local: {
			...base.local,
			events: [
				{ at: 1700000000, code: "lockSubmitted", reason: "ownerMissing" },
				{ at: 1699999000, code: "opened" },
			],
		},
	});
	render(<App />);
	fireEvent.click(await screen.findByText("View all"));
	expect(
		screen.getByText("Lock requested").querySelector("small")?.textContent,
	).toBe("You were out of view for longer than the absence window.");
	expect(screen.getByText("IDAR opened").querySelector("small")).toBeNull();
});

it("keeps unavailable liveness explicit in Diagnostics", async () => {
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Diagnostics"));
	expect(
		screen.getByText("Passive liveness").nextElementSibling?.textContent,
	).toBe("Unavailable in this build");
});

it("requires separate consent before saving executable paths", async () => {
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	ipc.mockResolvedValueOnce(["private.exe"]);
	fireEvent.click(button("List open apps"));
	fireEvent.click(await screen.findByLabelText("private.exe"));
	expect(button("Verify and save").disabled).toBe(true);
	fireEvent.click(screen.getByLabelText(/I agree to store/));
	fireEvent.click(button("Verify and save"));
	await screen.findByText(/Privacy settings saved/);
	expect(ipc).toHaveBeenCalledWith("set_shield", {
		prefs: { ...base.local.shield, apps: ["private.exe"] },
		consent: true,
	});
});
it("lets macOS choose apps to hide and requires protection for meetings", async () => {
	ipc.mockResolvedValue({ ...base, windows: false, platform: "macos" });
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	expect(button("Verify and start meeting").disabled).toBe(true);
	ipc.mockResolvedValueOnce(["/Applications/Mail.app"]);
	fireEvent.click(button("List open apps"));
	fireEvent.click(await screen.findByLabelText("/Applications/Mail.app"));
	screen.getByLabelText(/allow IDAR to hide these apps/);
});
it("allows early termination of a meeting", async () => {
	ipc.mockResolvedValueOnce({ ...base, meetingSeconds: 90 });
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	screen.getByText("1:30 remaining");
	fireEvent.click(button("End meeting"));
	await screen.findByText("Meeting ended.");
	expect(ipc).toHaveBeenCalledWith("set_meeting", { minutes: 0 });
});

it("enrolls on macOS with a fresh prompt for start and save", async () => {
	const mac = {
		...base,
		windows: false,
		platform: "macos",
		verification: true,
		local: { ...base.local, consent: true },
	};
	const report = {
		supported: true,
		enrolled: false,
		modelDir: "/models",
		missing: [],
		phase: "idle",
		samples: 0,
		target: 7,
		hint: null,
	};
	let phase = "idle";
	let enrolled = false;
	ipc.mockReset().mockImplementation(async (name: string) => {
		if (name === "enrollment_status")
			return {
				...report,
				phase,
				enrolled,
				samples: phase === "ready" ? 7 : 0,
			};
		if (name === "begin_enrollment") phase = "capturing";
		if (name === "start_enrollment_scan") phase = "ready";
		if (name === "commit_enrollment") {
			phase = "idle";
			enrolled = true;
		}
		return name === "get_status" ? mac : null;
	});
	render(<App />);
	fireEvent.click(await screen.findByText("Continue setup"));
	fireEvent.click(
		await screen.findByRole("button", {
			name: "Verify with Touch ID or password",
		}),
	);
	await screen.findByText("Enroll your face");
	expect(
		screen.getByText(/Each sample must pass a liveness check/),
	).toBeTruthy();
	fireEvent.click(button("Verify and start"));
	// The camera preview comes first; the scan starts only on Start.
	await screen.findByText("Fit your face inside the circle");
	expect(ipc.mock.calls.map(([name]) => name)).not.toContain(
		"start_enrollment_scan",
	);
	fireEvent.click(button("Start"));
	// A finished scan saves at once, which asks to verify again.
	await screen.findByText("Face enrolled successfully");
	const calls = ipc.mock.calls.map(([name]) => name);
	expect(calls).toContain("test_verification");
	expect(ipc).toHaveBeenCalledWith("begin_enrollment", {
		preview: expect.anything(),
	});
	expect(calls.indexOf("begin_enrollment")).toBeLessThan(
		calls.indexOf("start_enrollment_scan"),
	);
	expect(calls.indexOf("start_enrollment_scan")).toBeLessThan(
		calls.indexOf("commit_enrollment"),
	);
	expect(calls.filter((n) => n === "commit_enrollment")).toHaveLength(1);
});

it("lists missing model files before any prompt", async () => {
	ipc.mockReset().mockImplementation(async (name: string) => {
		if (name === "enrollment_status")
			return {
				supported: true,
				enrolled: false,
				modelDir: "/Users/test/models",
				missing: ["libonnxruntime.dylib"],
				phase: "idle",
				samples: 0,
				target: 7,
				hint: null,
			};
		return name === "get_status"
			? {
					...base,
					windows: false,
					platform: "macos",
					local: { ...base.local, consent: true },
				}
			: null;
	});
	render(<App />);
	fireEvent.click(await screen.findByText("Continue setup"));
	fireEvent.click(
		await screen.findByRole("button", {
			name: "Verify with Touch ID or password",
		}),
	);
	await screen.findByText("Add the face models");
	expect(screen.getByText("libonnxruntime.dylib")).toBeTruthy();
	expect(ipc.mock.calls.map(([n]) => n)).not.toContain("begin_enrollment");
});

it("shows the live preview only while capturing", async () => {
	ipc.mockReset().mockImplementation(async (name: string) => {
		if (name === "enrollment_status")
			return {
				supported: true,
				enrolled: false,
				modelDir: "/models",
				missing: [],
				phase: "capturing",
				samples: 3,
				target: 7,
				hint: "Look at the camera.",
			};
		return name === "get_status"
			? {
					...base,
					windows: false,
					platform: "macos",
					local: { ...base.local, consent: true },
				}
			: null;
	});
	render(<App />);
	fireEvent.click(await screen.findByText("Continue setup"));
	fireEvent.click(
		await screen.findByRole("button", {
			name: "Verify with Touch ID or password",
		}),
	);
	expect(
		await screen.findByRole("img", { name: "Live camera preview" }),
	).toBeTruthy();
	expect(screen.getByRole("dialog", { name: "Face scan" })).toBeTruthy();
	expect(button("Start")).toBeTruthy();
});

it("parses preview frames with face boxes", async () => {
	const { parseFrame } = await import("../src/Enrollment");
	const w = 2;
	const h = 1;
	const bytes = new Uint8Array(5 + 8 + w * h * 4);
	const view = new DataView(bytes.buffer);
	view.setUint16(0, w, true);
	view.setUint16(2, h, true);
	view.setUint8(4, 1);
	[1, 0, 1, 1].forEach((v, i) => view.setUint16(5 + i * 2, v, true));
	bytes.set([9, 8, 7, 255], 13);
	const frame = parseFrame(bytes.buffer);
	expect(frame?.boxes).toEqual([[1, 0, 1, 1]]);
	expect(Array.from(frame?.pixels.slice(0, 4) ?? [])).toEqual([9, 8, 7, 255]);
	expect(parseFrame(bytes.slice(0, 12).buffer)).toBeNull();
	expect(parseFrame("nope")).toBeNull();
});

const mac = {
	...base,
	windows: false,
	platform: "macos",
	startup: null,
	local: { ...base.local, consent: true },
};
it("rechecks Mac lock permission on focus without arming", async () => {
	ipc.mockResolvedValue({ ...mac, lockAccess: false });
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Diagnostics"));
	expect(screen.getByText("Not granted to this app")).toBeTruthy();
	ipc.mockResolvedValue({ ...mac, lockAccess: true });
	fireEvent.focus(window);
	await screen.findByText("Allowed");
	expect(ipc.mock.calls.some(([cmd]) => cmd === "arm")).toBe(false);
});

const live = (state: string, reason: string | null = null, dryRun = true) => ({
	...mac,
	armed: true,
	cameraActive: state !== "locked",
	monitor: {
		state,
		reason,
		camera: state !== "locked",
		dryRun,
		liveness: false,
		threshold: 0.363,
		lastOwnerMs: 800,
	},
});

it("turns protection on from the overview on macOS", async () => {
	ipc.mockResolvedValue(mac);
	render(<App />);
	await screen.findByText("Protection is off");
	ipc.mockResolvedValueOnce(null);
	fireEvent.click(button("Turn on protection"));
	await screen.findByText(/Your Mac locks when you step away\./);
	ipc.mockResolvedValueOnce(null);
	fireEvent.click(screen.getByRole("checkbox", { name: /Dry run/ }));
	fireEvent.click(button("Turn on protection"));
	await screen.findByText(/Lock requests are a dry run/);
	expect(
		ipc.mock.calls.filter(([cmd]) => cmd === "arm").map(([, a]) => a),
	).toEqual([{ dryRun: false }, { dryRun: true }]);
});

it("shows verification and safety details without development labels", async () => {
	ipc.mockResolvedValue(live("verified"));
	render(<App />);
	await screen.findByText("Protection is on");
	expect(screen.queryByText(/Development build|Development mode/i)).toBeNull();
	expect(screen.queryByText(/match threshold|0\.363|uncalibrated/i)).toBeNull();
	expect(screen.queryByText(/Dry-run lock|Liveness unavailable/i)).toBeNull();
	expect(screen.getByText("Just now")).toBeTruthy();
	expect(screen.queryByText("Turn on protection")).toBeNull();
	expect(screen.queryByText("Resume monitoring")).toBeNull();
	fireEvent.click(button("Diagnostics"));
	expect(
		screen.getByText("Recognition models").nextElementSibling?.textContent,
	).toBe("Loaded · match threshold 0.363 (uncalibrated)");
	expect(
		screen.getByText("Passive liveness").nextElementSibling?.textContent,
	).toBe("Unavailable · monitoring without liveness checks");
	expect(
		screen.getByText("Automatic locking").nextElementSibling?.textContent,
	).toBe("Dry run · verified");
});

it("keeps dry-run mode and active liveness in Diagnostics", async () => {
	const status = live("verified");
	status.monitor.liveness = true;
	ipc.mockResolvedValue(status);
	render(<App />);
	await screen.findByText("Protection is on");
	expect(screen.queryByText(/Dry-run lock|Liveness on/i)).toBeNull();
	fireEvent.click(button("Diagnostics"));
	expect(screen.getByText("Dry run · verified")).toBeTruthy();
	expect(
		screen.getByText("Passive liveness").nextElementSibling?.textContent,
	).toBe("On");
});

it("explains a dry-run lock and offers resume and turn off", async () => {
	ipc.mockResolvedValue(live("locked", "ownerMissing"));
	render(<App />);
	await screen.findByText("Would have locked");
	expect(screen.getByText(/out of view for longer/)).toBeTruthy();
	ipc.mockResolvedValueOnce(null);
	fireEvent.click(button("Resume monitoring"));
	await screen.findByText(/Monitoring resumed/);
	ipc.mockRejectedValueOnce("Verification was canceled or unsuccessful.");
	fireEvent.click(button("Turn off protection"));
	await screen.findByText(/canceled or unsuccessful/);
	const calls = ipc.mock.calls.map(([cmd]) => cmd);
	expect(calls).toContain("resume_monitoring");
	expect(calls).toContain("disarm");
});

it("explains a real lock and waits for macOS", async () => {
	ipc.mockResolvedValue(live("lockRequested", "replacement", false));
	render(<App />);
	await screen.findByText("Locking");
	expect(screen.getByText(/Waiting for macOS to confirm/)).toBeTruthy();
	expect(screen.queryByText(/Real lock/)).toBeNull();
	fireEvent.click(button("Diagnostics"));
	expect(screen.getByText("Real lock · lockRequested")).toBeTruthy();
	cleanup();
	ipc.mockResolvedValue(live("locked", "ownerMissing", false));
	render(<App />);
	await screen.findByText("Locked");
	expect(button("Resume monitoring")).toBeTruthy();
});

it("offers retry or turn off when remembered protection failed to start", async () => {
	ipc.mockResolvedValue({
		...mac,
		restoreError: "Enroll your face before turning on protection.",
		local: { ...mac.local, protection: { dryRun: true } },
	});
	render(<App />);
	await screen.findByText(/didn't start after IDAR opened/);
	ipc.mockResolvedValueOnce(null);
	fireEvent.click(button("Try again"));
	await screen.findByText(/stays on after IDAR restarts/);
	expect(ipc.mock.calls.find(([cmd]) => cmd === "arm")?.[1]).toEqual({
		dryRun: true,
	});
	expect(button("Turn off protection")).toBeTruthy();
});

it("lets macOS change launch at login", async () => {
	ipc.mockResolvedValue({ ...mac, startup: false });
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	expect(screen.getByText(/Start IDAR in the menu bar/)).toBeTruthy();
	const toggle = screen.getByRole("switch");
	expect(toggle.disabled).toBe(false);
	ipc.mockResolvedValueOnce(null);
	fireEvent.click(toggle);
	await screen.findByText("Startup setting saved.");
	expect(ipc).toHaveBeenCalledWith("set_startup", { enabled: true });
});
it("shows the pause countdown and resumes early on Windows", async () => {
	const paused = {
		...base,
		platform: "windows",
		verification: true,
		armed: true,
		cameraActive: false,
		local: { ...base.local, consent: true },
		monitor: {
			state: "paused",
			reason: null,
			camera: false,
			dryRun: false,
			liveness: false,
			threshold: 0.363,
			lastOwnerMs: 1000,
			pauseSeconds: 245,
		},
	};
	ipc
		.mockReset()
		.mockImplementation(async (name: string) =>
			name === "get_status" ? paused : null,
		);
	render(<App />);
	await screen.findByText("Paused · 4:05 left");
	fireEvent.click(button("Resume now"));
	await screen.findByText(/Monitoring resumed/);
	expect(ipc).toHaveBeenCalledWith("resume_monitoring", undefined);
});

it("uses a stable Mac camera ID and shows a disconnected selection", async () => {
	const current = { ...mac, local: { ...mac.local, cameraId: "gone" } };
	ipc.mockResolvedValue(current);
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	expect(ipc.mock.calls.some(([cmd]) => cmd === "list_cameras")).toBe(false);
	ipc.mockResolvedValueOnce([
		["first", "USB"],
		["second", "USB"],
	]);
	fireEvent.click(button("List cameras"));
	await screen.findByText(/Saved camera unavailable/);
	expect(button("Verify and save camera").disabled).toBe(true);
	fireEvent.change(screen.getByLabelText(/Camera for enrollment/), {
		target: { value: "second" },
	});
	ipc.mockRejectedValueOnce("Verification canceled");
	fireEvent.click(button("Verify and save camera"));
	await screen.findByText("Verification canceled");
	expect(ipc).toHaveBeenCalledWith("select_camera", { id: "second" });
	expect(screen.getByText(/Saved camera unavailable/)).toBeTruthy();
});

it("starts an authenticated live meeting only with a verified Mac owner", async () => {
	const verified = {
		...live("verified", null, false),
		local: {
			...mac.local,
			shield: { ...mac.local.shield, apps: ["/Applications/Test.app"] },
		},
	};
	ipc.mockResolvedValue(verified);
	render(<App />);
	await screen.findByText("Protection is on");
	fireEvent.click(button("Settings"));
	expect(button("List cameras").disabled).toBe(true);
	expect(button("List open apps").disabled).toBe(true);
	expect(button("Verify and start meeting").disabled).toBe(false);
	fireEvent.change(screen.getByLabelText("Duration"), {
		target: { value: "30" },
	});
	ipc
		.mockResolvedValueOnce(null)
		.mockResolvedValue({ ...verified, meetingSeconds: 1800 });
	fireEvent.click(button("Verify and start meeting"));
	await screen.findByText("30:00 remaining");
	expect(ipc).toHaveBeenCalledWith("set_meeting", { minutes: 30 });
	expect(button("End meeting").disabled).toBe(false);
});

it("distinguishes a Mac dry shield from actual hiding", async () => {
	ipc.mockResolvedValue(live("shielded"));
	render(<App />);
	await screen.findByText("Would hide selected apps");
	screen.getByText(/No apps were hidden/);
});

it("keeps protection on when Mac verification for turning it off is canceled", async () => {
	ipc.mockResolvedValue(live("verified", null, false));
	render(<App />);
	await screen.findByText("Protection is on");
	ipc.mockRejectedValueOnce("Verification denied");
	fireEvent.click(button("Turn off protection"));
	await screen.findByText("Verification denied");
	screen.getByText("Protection is on");
	expect(ipc).toHaveBeenCalledWith("disarm", undefined);
});

it("preserves an existing Mac enrollment on canceled replacement or deletion", async () => {
	let attempts = 0;
	ipc.mockReset().mockImplementation(async (name: string) => {
		if (name === "get_status") return mac;
		if (name === "enrollment_status")
			return {
				supported: true,
				enrolled: true,
				missing: [],
				phase: "idle",
				samples: 0,
				target: 7,
				hint: null,
			};
		if (name === "begin_enrollment" || name === "delete_enrollment")
			throw new Error(`Prompt canceled ${++attempts}`);
		return null;
	});
	render(<App />);
	fireEvent.click(await screen.findByText("Continue setup"));
	fireEvent.click(
		await screen.findByRole("button", {
			name: "Verify with Touch ID or password",
		}),
	);
	await screen.findByText("Your face is enrolled");
	fireEvent.click(button("Replace enrollment"));
	await screen.findByText(/Prompt canceled 1/);
	fireEvent.click(button("Delete enrollment"));
	await screen.findByText(/Prompt canceled 2/);
	screen.getByText("Your face is enrolled");
	expect(ipc.mock.calls.map(([name]) => name)).not.toContain(
		"commit_enrollment",
	);
});

it("discards unfinished Mac enrollment when leaving Setup", async () => {
	ipc.mockReset().mockImplementation(async (name: string) => {
		if (name === "get_status") return mac;
		if (name === "enrollment_status")
			return {
				supported: true,
				enrolled: false,
				missing: [],
				phase: "capturing",
				samples: 1,
				target: 7,
				hint: null,
			};
		return null;
	});
	render(<App />);
	fireEvent.click(await screen.findByText("Continue setup"));
	fireEvent.click(
		await screen.findByRole("button", {
			name: "Verify with Touch ID or password",
		}),
	);
	await screen.findByText("Fit your face inside the circle");
	fireEvent.click(button("Settings"));
	expect(ipc).toHaveBeenCalledWith("cancel_enrollment");
});

it("requires an explicit action to migrate the previous Mac login item", async () => {
	ipc.mockResolvedValue({ ...mac, startup: true, legacyStartup: true });
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	expect(ipc.mock.calls.map(([cmd]) => cmd)).not.toContain("set_startup");
	ipc.mockRejectedValueOnce("Verification canceled");
	fireEvent.click(button("Verify and migrate login item"));
	await screen.findByText("Verification canceled");
	expect(ipc).toHaveBeenCalledWith("set_startup", { enabled: true });
	expect(screen.getByRole("switch").getAttribute("aria-checked")).toBe("true");
});

it("shows pending Mac approval separately from active startup", async () => {
	ipc.mockResolvedValue({ ...mac, startup: true, startupPending: true });
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Settings"));
	screen.getByText(/Approve IDAR in System Settings/);
	expect(screen.getByRole("switch").getAttribute("aria-checked")).toBe("false");
});

it("explains camera breaks and shows the next Balanced check", async () => {
	const status = live("verified");
	ipc.mockResolvedValue({
		...status,
		cameraActive: false,
		monitor: { ...status.monitor, camera: false, nextCheckSeconds: 4 },
	});
	render(<App />);
	await screen.findByText(/Next camera check in 4 s/);
	expect(screen.getByText("Balanced · 1.5 s · 5 s breaks")).toBeTruthy();
	fireEvent.click(button("Settings"));
	expect(screen.getByText(/Continuous camera checks/)).toBeTruthy();
	expect(screen.getByText(/5 seconds plus camera startup time/)).toBeTruthy();
});

it("offers the local privacy policy before Mac camera consent", async () => {
	ipc.mockResolvedValue({ ...base, windows: false, platform: "macos" });
	render(<App />);
	await screen.findByText("Protection is off");
	fireEvent.click(button("Setup"));
	expect(
		(await screen.findByRole("link", { name: "Privacy policy" })).getAttribute(
			"href",
		),
	).toBe("./privacy.html");
});

it("offers an explicit restart after an interactive Accessibility request", async () => {
	ipc.mockResolvedValue({ ...mac, lockAccess: false });
	render(<App />);
	await screen.findByText("Protection is off");
	expect(screen.queryByRole("dialog")).toBeNull();
	ipc
		.mockRejectedValueOnce("Enable IDAR in Accessibility")
		.mockResolvedValueOnce({
			...mac,
			lockAccess: false,
			accessibilityPrompt: true,
		});
	fireEvent.click(button("Turn on protection"));
	await screen.findByRole("dialog", { name: "Reopen IDAR?" });
	expect(
		ipc.mock.calls.some(([cmd]) => cmd === "reopen_after_accessibility"),
	).toBe(false);
	fireEvent.click(button("Quit & Reopen"));
	await screen.findByText("Reopening IDAR…");
	expect(ipc).toHaveBeenCalledWith("reopen_after_accessibility", undefined);
});

it("allows continuing when Accessibility takes effect on return", async () => {
	ipc
		.mockResolvedValueOnce({
			...mac,
			accessibilityPrompt: true,
			lockAccess: false,
		})
		.mockResolvedValue({ ...mac, lockAccess: true });
	render(<App />);
	await screen.findByRole("dialog", { name: "Reopen IDAR?" });
	expect(button("Later")).toBeTruthy();
	fireEvent.focus(window);
	fireEvent.click(await screen.findByRole("button", { name: "Continue" }));
	expect(screen.queryByRole("dialog")).toBeNull();
	expect(ipc.mock.calls.every(([cmd]) => cmd === "get_status")).toBe(true);
});

it("shows the StoreKit annual price and handles pending purchases and restore", async () => {
	let active = false;
	ipc.mockImplementation(async (cmd, args) => {
		if (cmd === "get_status") return { ...mac, store: true };
		const { action } = args as { action: string };
		if (action === "price") return "US$5.00";
		if (action === "purchase") return "pending";
		if (action === "restore") active = true;
		return active ? "active" : "inactive";
	});
	render(<App />);
	fireEvent.click(await screen.findByText("Subscribe · US$5.00 / year"));
	await screen.findByText(/Purchase pending/);
	expect(screen.queryByText("IDAR Annual · Active")).toBeNull();
	fireEvent.click(button("Restore purchases"));
	await screen.findByText("IDAR Annual · Active");
	expect(ipc.mock.calls.some(([cmd]) => cmd === "arm")).toBe(false);
});
it("does not offer a subscription outside the Store", async () => {
	ipc.mockResolvedValue({ ...mac, store: false });
	render(<App />);
	await screen.findByText("Protection is off");
	expect(screen.queryByText("IDAR Annual")).toBeNull();
	expect(ipc.mock.calls.some(([cmd]) => cmd === "annual_plan")).toBe(false);
});
