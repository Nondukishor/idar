import { invoke, isTauri } from "@tauri-apps/api/core";

export type ShieldPrefs = {
	apps: string[];
	confirmMs: number;
	restoreMs: number;
};
export const listApps = () => invoke<string[]>("list_shield_apps");
export const labels = {
	shieldChanged: "Privacy shield settings changed",
	enrollmentSaved: "Face enrollment saved",
	enrollmentDeleted: "Face enrollment deleted",
	opened: "FaceSentinel opened",
	consentGranted: "Camera consent recorded",
	consentRevoked: "Camera consent withdrawn",
	profileChanged: "Absence profile changed",
	startupEnabled: "Launch at sign-in enabled",
	startupDisabled: "Launch at sign-in disabled",
	simulation: "Lock simulation passed",
	lockSubmitted: "Windows lock requested",
	lockFailed: "Windows lock request failed",
	retentionChanged: "Activity retention changed",
};
export type Entry = { at: number; code: keyof typeof labels };
export type Profile = "balanced" | "strict";
export type Status = {
	meetingSeconds: number;
	local: {
		shield: ShieldPrefs;
		consent: boolean;
		profile: Profile;
		retentionDays: number;
		events: Entry[];
	};
	windows: boolean;
	platform?: "windows" | "macos" | "other";
	verification?: boolean;
	startup: boolean | null;
	cameraActive: boolean;
	armed: boolean;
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
	set_shield: { prefs: ShieldPrefs; consent: boolean };
	set_meeting: { minutes: number };
	simulate_shield: undefined;
	set_consent: { enabled: boolean };
	set_profile: { profile: Profile };
	set_startup: { enabled: boolean };
	set_retention: { days: number };
	simulate: undefined;
	test_verification: undefined;
	clear_activity: undefined;
	lock_now: undefined;
	export_activity: undefined;
};
export async function execute<K extends keyof Commands>(
	name: K,
	args: Commands[K],
) {
	if (!desktop) throw new Error("Open the desktop app to perform this action.");
	return invoke<number | string | null>(name, args);
}
