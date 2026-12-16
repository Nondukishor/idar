import { invoke, isTauri } from "@tauri-apps/api/core";

export type ShieldPrefs = {
	apps: string[];
	confirmMs: number;
	restoreMs: number;
};
export const listCameras = () => invoke<[string, string][]>("list_cameras");
export const listApps = () => invoke<string[]>("list_shield_apps");
export const labels = {
	shieldChanged: "Privacy shield settings changed",
	enrollmentSaved: "Face enrollment saved",
	enrollmentDeleted: "Face enrollment deleted",
	opened: "IDAR opened",
	consentGranted: "Camera consent recorded",
	consentRevoked: "Camera consent withdrawn",
	profileChanged: "Absence profile changed",
	lockDelayChanged: "Lock delay changed",
	startupEnabled: "Launch at sign-in enabled",
	startupDisabled: "Launch at sign-in disabled",
	simulation: "Lock simulation passed",
	lockSubmitted: "Lock requested",
	lockFailed: "Lock request failed",
	retentionChanged: "Activity retention changed",
	protectionOn: "Protection turned on (lock dry run)",
	protectionOff: "Protection turned off",
	dryRunLock: "Dry run: a lock would have been requested",
	protectionFault: "Protection fault",
	protectionPaused: "Protection paused",
	protectionResumed: "Protection resumed after a pause",
};
export type MonitorState =
	| "starting"
	| "verified"
	| "uncertain"
	| "shielded"
	| "lockRequested"
	| "locked"
	| "fault"
	| "paused"
	| "disabled"
	| "enrolling";
export type Monitor = {
	state: MonitorState;
	reason: string | null;
	camera: boolean;
	dryRun: boolean;
	liveness: boolean;
	threshold: number;
	lastOwnerMs: number | null;
	/** Seconds left while paused. */
	pauseSeconds?: number | null;
	nextCheckSeconds?: number | null;
};
export const reasons: Record<string, string> = {
	startupExpired: "You weren't recognized soon enough after start-up.",
	ownerMissing: "You were out of view for longer than the absence window.",
	replacement: "Someone other than you was in front of the camera.",
	spoof: "The liveness check flagged a presentation attack.",
	additionalFace: "Another face stayed in view.",
	shieldFailed: "The privacy shield could not cover windows.",
	cameraFailed: "The camera stopped or disconnected.",
	inferenceFailed: "The face models failed on a frame.",
	staleStream: "Frames stopped arriving in time.",
	clockRegression: "The monotonic clock went backwards.",
	requestRejected: "The lock request was rejected.",
	confirmationTimeout: "The lock was not confirmed in time.",
};
/** `reason` is the policy's reason code, recorded with lock and fault events. */
export type Entry = {
	at: number;
	code: keyof typeof labels;
	reason?: string | null;
};
export type Profile = "balanced" | "strict";
export type Status = {
	meetingSeconds: number;
	local: {
		cameraId?: string;
		shield: ShieldPrefs;
		consent: boolean;
		profile: Profile;
		/** The owner's lock delay; absent means the profile default. */
		lockDelayMs?: number | null;
		retentionDays: number;
		events: Entry[];
		protection?: { dryRun: boolean } | null;
	};
	windows: boolean;
	platform?: "windows" | "macos" | "other";
	verification?: boolean;
	startup: boolean | null;
	legacyStartup?: boolean;
	startupPending?: boolean;
	recognitionProfile?: string;
	distribution?: boolean;
	store?: boolean;
	lockAccess?: boolean;
	accessibilityPrompt?: boolean;
	cameraActive: boolean;
	armed: boolean;
	monitor?: Monitor | null;
	restoreError?: string | null;
	version: string;
};
export const desktop = isTauri();
export const read = (): Promise<Status> =>
	desktop
		? invoke("get_status")
		: Promise.resolve({
				windows: false,
				meetingSeconds: 0,
				startup: null,
				cameraActive: false,
				armed: false,
				version: "preview",
				local: {
					consent: false,
					shield: { apps: [], confirmMs: 300, restoreMs: 1000 },
					profile: "balanced",
					retentionDays: 30,
					events: [],
				},
			});
type Commands = {
	select_camera: { id: string };
	set_shield: { prefs: ShieldPrefs; consent: boolean };
	set_meeting: { minutes: number };
	simulate_shield: undefined;
	set_consent: { enabled: boolean };
	set_profile: { profile: Profile };
	set_lock_delay: { delayMs: number | null };
	set_startup: { enabled: boolean };
	set_retention: { days: number };
	simulate: undefined;
	test_verification: undefined;
	clear_activity: undefined;
	lock_now: undefined;
	reopen_after_accessibility: undefined;
	open_updates: undefined;
	export_activity: undefined;
	arm: { dryRun: boolean };
	disarm: undefined;
	resume_monitoring: undefined;
};
export async function execute<K extends keyof Commands>(
	name: K,
	args: Commands[K],
) {
	if (!desktop) throw new Error("Open the desktop app to perform this action.");
	return invoke<number | string | null>(name, args);
}
