import { AnnualPlan } from "./AnnualPlan";
import { CameraChoice } from "./CameraChoice";
import { ShieldSettings } from "./ShieldSettings";
import { Enrollment } from "./Enrollment";
import { useEffect, useState, useRef, useCallback } from "react";

import {
	Shield,
	LayoutDashboard,
	ScanFace,
	Settings2,
	History,
	LifeBuoy,
	Activity,
	VideoOff,
	Timer,
	ArrowRight,
	ChevronRight,
	CloudOff,
	LockKeyhole,
	Play,
	Check,
	Download,
	Trash2,
	RefreshCw,
	Monitor,
	Fingerprint,
	X,
	CircleCheck,
	Laptop,
	ShieldOff,
	CircleAlert,
	Menu,
	Info,
	ExternalLink,
} from "lucide-react";
import {
	desktop,
	labels,
	reasons,
	execute,
	read,
	type Entry,
	type Monitor as LiveMonitor,
	type Profile,
	type Status,
} from "./api";
import { Emblem, type Tone } from "./Emblem";
import "./style.css";

const pages = {
	Overview: LayoutDashboard,
	Setup: ScanFace,
	Settings: Settings2,
	Activity: History,
	Diagnostics: Activity,
	Recovery: LifeBuoy,
	About: Info,
};
type Page = keyof typeof pages;
const links = Object.keys(pages) as Page[];
/** Lock delays offered in Settings; the backend accepts only these. */
const DELAYS = [500, 1000, 1500, 3000, 5000, 10_000, 15_000, 30_000, 60_000];
const seconds = (ms: number) => (ms < 60_000 ? `${ms / 1000} s` : "1 min");
const fmt = new Intl.DateTimeFormat(undefined, {
	dateStyle: "medium",
	timeStyle: "short",
});

function Events({ entries }: { entries: Entry[] }) {
	if (!entries.length) return <p className="empty">No activity recorded.</p>;
	const counts = new Map<string, number>();
	const occurrence = (e: Entry) => {
		const key = e.code + e.at;
		const n = counts.get(key) ?? 0;
		counts.set(key, n + 1);
		return n;
	};
	return (
		<ul className="events">
			{entries.map((e) => (
				<li key={`${e.at}-${e.code}-${occurrence(e)}`}>
					<span className="glyph">
						{e.code === "simulation" ? (
							<Play />
						) : e.code === "opened" ? (
							<Monitor />
						) : e.code === "dryRunLock" ? (
							<LockKeyhole />
						) : e.code === "lockFailed" || e.code === "protectionFault" ? (
							<CircleAlert />
						) : (
							<Shield />
						)}
					</span>
					<span className="what">
						{labels[e.code]}
						{e.reason && <small>{reasons[e.reason] ?? e.reason}</small>}
					</span>
					<time dateTime={new Date(e.at * 1000).toISOString()}>
						{fmt.format(e.at * 1000)}
					</time>
				</li>
			))}
		</ul>
	);
}

const ago = (ms: number | null | undefined) =>
	ms == null
		? "Never"
		: ms < 1500
			? "Just now"
			: ms < 120_000
				? `${Math.round(ms / 1000)} s ago`
				: `${Math.round(ms / 60_000)} min ago`;

/** Ring tone and status pill label; the headline names the exact state. */
function toneOf(m: LiveMonitor | null): [Tone, string] {
	switch (m?.state) {
		case undefined:
			return ["off", "Protection off"];
		case "starting":
			return ["watching", "Protection on"];
		case "verified":
			return ["watching", "Protection on"];
		case "uncertain":
		case "shielded":
		case "lockRequested":
			return ["checking", "Protection on"];
		case "locked":
			return ["rest", "Protection on"];
		case "paused":
			return ["rest", "Protection on"];
		default:
			return ["fault", "Needs attention"];
	}
}

/** Headline and explanation for the live protection state. */
function describe(m: LiveMonitor, os: string): { title: string; text: string } {
	const why = m.reason ? (reasons[m.reason] ?? m.reason) : "";
	switch (m.state) {
		case "starting":
			return {
				title: "Looking for you",
				text: "The camera is starting. Face the screen so IDAR can verify you.",
			};
		case "verified":
			if (m.nextCheckSeconds != null) {
				return {
					title: "Protection is on",
					text:
						m.nextCheckSeconds > 0
							? `Verified. Next camera check in ${m.nextCheckSeconds} s. Departures during this break are detected at the next check.`
							: "Starting the next camera check.",
				};
			}
			return {
				title: "Protection is on",
				text: "You are verified. Stepping away starts the absence timer. To step away on purpose, choose Pause protection in the tray icon menu.",
			};
		case "shielded":
			return {
				title: m.dryRun ? "Would hide selected apps" : "Privacy shield active",
				text: m.dryRun
					? "Dry run. No apps were hidden."
					: "Selected apps stay hidden until you are verified alone again.",
			};
		case "uncertain":
			return {
				title: "Not sure it's you",
				text: "No confident match on recent frames. The absence timer is running.",
			};
		case "lockRequested":
		case "locked":
			if (m.dryRun)
				return {
					title: "Would have locked",
					text: `${why} This is a dry run, so nothing was locked. The camera is off until you resume.`,
				};
			return m.state === "locked"
				? {
						title: "Locked",
						text: `${why} Sign in to ${os} to unlock. IDAR verifies you again afterwards. If this page still shows Locked after you signed in, choose Resume monitoring.`,
					}
				: {
						title: "Locking",
						text: `${why} Waiting for ${os} to confirm the lock.`,
					};
		case "paused": {
			const left = m.pauseSeconds ?? 0;
			const clock = `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
			return {
				title: `Paused · ${clock} left`,
				text: "The camera is off and nothing locks automatically. Protection resumes by itself when the time is up, and verifies you again.",
			};
		}
		case "fault":
			return {
				title: "Protection fault",
				text: `${why || "Monitoring stopped."} Turn protection off, then on again.`,
			};
		default:
			return { title: "Protection is on", text: "" };
	}
}

export function App() {
	const [page, select] = useState<Page>("Overview");
	const [status, set] = useState<Status>();
	const [message, notice] = useState("");
	const [error, fail] = useState("");
	const [busy, working] = useState(false);
	const [menu, expand] = useState(false);
	const [step, go] = useState(0);
	const [agreed, agree] = useState(false);
	const [confirm, ask] = useState<"clear_activity" | "lock_now" | null>(null);
	const [reopen, promptReopen] = useState(false);
	const reopenDialog = useRef<HTMLDialogElement>(null);
	const dialog = useRef<HTMLDialogElement>(null);
	const title = useRef<HTMLHeadingElement>(null);
	const refresh = useCallback(async () => {
		try {
			const next = await read();
			set(next);
			if (next.platform === "macos" && next.accessibilityPrompt)
				promptReopen(true);
			fail("");
		} catch (e) {
			set(undefined);
			fail(String(e));
		}
	}, []);
	useEffect(() => {
		refresh();
		window.addEventListener("focus", refresh);
		return () => window.removeEventListener("focus", refresh);
	}, [refresh]);
	useEffect(() => {
		if (confirm) dialog.current?.showModal();
		else dialog.current?.close();
	}, [confirm]);
	useEffect(() => {
		if (reopen && !confirm) reopenDialog.current?.showModal();
		else reopenDialog.current?.close();
	}, [reopen, confirm]);
	function navigate(next: Page) {
		select(next);
		expand(false);
		notice("");
		if (status) fail("");
		go(status?.local.consent ? 1 : 0);
		agree(false);
		window.scrollTo(0, 0);
		title.current?.focus();
	}
	async function run(action: () => Promise<string>, checkAccess = false) {
		working(true);
		notice("");
		fail("");
		try {
			const text = await action();
			await refresh();
			notice(text);
		} catch (e) {
			if (checkAccess) await refresh();
			fail(String(e));
		} finally {
			working(false);
		}
	}
	const meetingActive =
		Boolean(status?.meetingSeconds) || Boolean(status?.armed);
	useEffect(() => {
		if (!meetingActive) return;
		const timer = window.setInterval(refresh, 1000);
		return () => window.clearInterval(timer);
	}, [meetingActive, refresh]);
	const local = status?.local;
	const windows = status?.windows === true;
	const mac = status?.platform === "macos";
	/** Live protection and enrollment run on macOS and Windows. */
	const native = mac || windows;
	const os = mac ? "macOS" : "Windows";
	const verifier = mac ? "Touch ID or your password" : "Windows";
	const strict = local?.profile === "strict";
	const unavailable = busy || !desktop;
	const live = status?.monitor ?? null;
	const armed = status?.armed === true;
	const [dryRun, setDryRun] = useState(false);
	const remembered = local?.protection ?? null;
	const arm = (mode = dryRun) =>
		run(async () => {
			await execute("arm", { dryRun: mode });
			const kept = " It stays on after IDAR restarts until you turn it off.";
			return mode
				? `Protection is on. Lock requests are a dry run: they are logged, and nothing is locked.${kept}`
				: `Protection is on. Your Mac locks when you step away.${kept}`;
		}, mac && !mode);
	const disarm = () =>
		run(async () => {
			await execute("disarm", undefined);
			return "Protection is off. The camera is off.";
		});
	const resume = () =>
		run(async () => {
			await execute("resume_monitoring", undefined);
			return "Monitoring resumed. Face the camera to verify.";
		});
	const defaultDelay = strict ? 500 : 1500;
	const delay = local?.lockDelayMs ?? defaultDelay;
	const changeDelay = (ms: number) =>
		run(async () => {
			// The profile default is stored as no choice, so it follows the profile.
			await execute("set_lock_delay", {
				delayMs: ms === defaultDelay ? null : ms,
			});
			return `Lock delay set to ${seconds(ms)}. It applies the next time protection starts.`;
		});
	const changeProfile = (profile: Profile) =>
		run(async () => {
			await execute("set_profile", { profile });
			return "Absence profile saved.";
		});
	const checkUpdates = () =>
		run(async () => {
			await execute("open_updates", undefined);
			return status?.store
				? "Opened App Store updates."
				: "Opened the IDAR updates page in your browser.";
		});
	const simulate = () =>
		run(async () => {
			const delay = await execute("simulate", undefined);
			return `Simulation passed. After ${delay} ms of simulated absence, the test locker received one request and confirmed it. No system lock was requested.`;
		});
	const activity = local && (
		<section className="card">
			<div className="row">
				<h2>{page === "Overview" ? "Recent activity" : "Local events"}</h2>
				{page === "Overview" ? (
					<button
						type="button"
						className="link"
						onClick={() => navigate("Activity")}
					>
						View all <ArrowRight />
					</button>
				) : (
					<small>{local.retentionDays} days · 256 max</small>
				)}
			</div>
			<Events
				entries={page === "Overview" ? local.events.slice(0, 3) : local.events}
			/>
		</section>
	);
	return (
		<div className="shell">
			<aside className={menu ? "open" : ""}>
				<div className="brand">
					<img src="/facesentinel.svg" width="44" height="44" alt="" />
					<span>
						IDAR<small className="brand-subtitle">Is Desk Auth Risk</small>
					</span>
				</div>
				<nav aria-label="Main">
					{links.map((name, i) => {
						const Icon = pages[name];
						return (
							<button
								type="button"
								key={name}
								className={i === 4 ? "divider" : ""}
								aria-current={name === page ? "page" : undefined}
								onClick={() => navigate(name)}
							>
								<Icon />
								{name}
							</button>
						);
					})}
				</nav>
				<div className="build">
					<Laptop />{" "}
					<span>
						{desktop ? `Version ${status?.version ?? "—"}` : "Browser preview"}
					</span>
				</div>
			</aside>
			<main>
				<header>
					<button
						type="button"
						className="mobile"
						aria-label="Navigation"
						aria-expanded={menu}
						onClick={() => expand(!menu)}
					>
						<Menu />
					</button>
					<h1 ref={title} tabIndex={-1}>
						{page}
					</h1>
					<span className="local">
						<CloudOff />
						{status?.store ? "On-device face checks" : "Offline only"}
					</span>
					{(windows || mac) && (
						<button
							type="button"
							disabled={busy}
							onClick={() => ask("lock_now")}
						>
							<LockKeyhole />
							Lock now
						</button>
					)}
				</header>
				<div className="content">
					{!desktop && (
						<p className="banner">
							Browser preview · Open the desktop app to save changes and run
							diagnostics.
						</p>
					)}
					{error && (
						<div className="banner error" role="alert">
							{error}
							<button type="button" onClick={refresh}>
								Refresh
							</button>
						</div>
					)}
					{message && (
						<div className="banner" role="status">
							<CircleCheck />
							{message}
							<button
								type="button"
								aria-label="Dismiss"
								className="link"
								onClick={() => notice("")}
							>
								<X />
							</button>
						</div>
					)}
					{!status && !error && <p>Reading local settings…</p>}
					{status?.restoreError && !armed && (
						<div className="banner error" role="alert">
							Protection was on but didn't start after IDAR opened:{" "}
							{status.restoreError}
							<button
								type="button"
								disabled={unavailable}
								onClick={() => arm(remembered?.dryRun ?? false)}
							>
								Try again
							</button>
							<button type="button" disabled={unavailable} onClick={disarm}>
								Turn off protection
							</button>
						</div>
					)}
					{status && local && (
						<>
							{page === "Overview" && (
								<>
									<section className={`hero tone-${toneOf(live)[0]}`}>
										<Emblem tone={toneOf(live)[0]} />
										<div className="heroText">
											<span className="pill">
												<i />
												{toneOf(live)[1]}
											</span>
											<h2>
												{live ? describe(live, os).title : "Protection is off"}
											</h2>
											{mac && meetingActive && status.meetingSeconds > 0 && (
												<p>
													Meeting · {Math.floor(status.meetingSeconds / 60)}:
													{String(status.meetingSeconds % 60).padStart(2, "0")}{" "}
													remaining · Owner checks continue
												</p>
											)}
											<p>
												{live
													? describe(live, os).text
													: mac
														? "For real locking, IDAR opens Accessibility settings if permission is missing. Enable IDAR there, then return and turn on protection."
														: windows
															? "Turn on protection to watch for you with the camera. Windows locks your session when you step away."
															: "Automatic locking is unavailable in this build. Use your system shortcut when you step away."}
											</p>
											<div className="actions">
												{armed ? (
													<>
														{(live?.state === "locked" ||
															live?.state === "paused") && (
															<button
																type="button"
																className="mint"
																disabled={unavailable}
																onClick={resume}
															>
																<Play />
																{live.state === "paused"
																	? "Resume now"
																	: "Resume monitoring"}
															</button>
														)}
														<button
															type="button"
															className="ghost"
															disabled={unavailable}
															onClick={disarm}
														>
															<ShieldOff />
															Turn off protection
														</button>
													</>
												) : (
													<>
														{native && (
															<>
																<button
																	type="button"
																	className="mint"
																	disabled={unavailable || !local.consent}
																	onClick={() => arm()}
																>
																	<Shield />
																	Turn on protection
																</button>
																<label>
																	<input
																		type="checkbox"
																		checked={dryRun}
																		disabled={unavailable}
																		onChange={(e) =>
																			setDryRun(e.target.checked)
																		}
																	/>
																	Dry run (log lock requests, don't lock)
																</label>
															</>
														)}
														<button
															type="button"
															className={native ? "ghost" : "mint"}
															onClick={() => navigate("Setup")}
														>
															{local.consent ? "Continue setup" : "Start setup"}
															<ArrowRight />
														</button>
														<button
															type="button"
															className="ghost"
															disabled={unavailable}
															onClick={simulate}
														>
															<Play />
															Run simulation
														</button>
													</>
												)}
											</div>
										</div>
									</section>
									{status.store && <AnnualPlan armed={armed} />}
									<div className="metrics">
										<button type="button" onClick={() => navigate("Setup")}>
											<span className="glyph">
												<VideoOff />
											</span>
											<span>
												Camera
												<strong>
													{status.cameraActive ? "Active" : "Off"}
												</strong>
											</span>
											<ChevronRight />
										</button>
										<button type="button" onClick={() => navigate("Settings")}>
											<span className="glyph">
												<Timer />
											</span>
											<span>
												Absence profile
												<strong>
													{strict ? "Strict" : "Balanced"} · {seconds(delay)}
													{!strict && mac && " · 5 s breaks"}
												</strong>
											</span>
											<ChevronRight />
										</button>
										<button
											type="button"
											onClick={() => navigate("Diagnostics")}
										>
											<span className="glyph">
												<ScanFace />
											</span>
											<span>
												Last verification
												<strong>{ago(live?.lastOwnerMs)}</strong>
											</span>
											<ChevronRight />
										</button>
									</div>
									{activity}
								</>
							)}
							{page === "Setup" && (
								<>
									<div className="steps">
										{["Consent", "Verification", "Enrollment"].map((s, i) => (
											<span
												key={s}
												aria-current={step === i ? "step" : undefined}
											>
												<b>{step > i ? <Check /> : i + 1}</b>
												{s}
											</span>
										))}
									</div>
									<section className="card prose">
										{step === 0 && (
											<>
												<VideoOff />
												<h2>Camera and privacy</h2>
												<p>
													IDAR will need your camera to check your presence.
													Frames stay in memory. Enrollment would save an
													encrypted face template on this computer.
												</p>
												<p>
													{mac
														? "Consent allows camera use for enrollment and monitoring. Choose a camera in Settings if you have more than one."
														: "This build only records your choice. It cannot open the camera for enrollment or turn on monitoring."}
												</p>
												{mac && <a href="./privacy.html">Privacy policy</a>}
												{local.consent ? (
													<button
														type="button"
														disabled={unavailable}
														onClick={() =>
															run(async () => {
																await execute("set_consent", {
																	enabled: false,
																});
																agree(false);
																return "Consent withdrawn.";
															})
														}
													>
														Withdraw consent
													</button>
												) : (
													<label>
														<input
															type="checkbox"
															disabled={unavailable}
															checked={agreed}
															onChange={(e) => agree(e.target.checked)}
														/>
														I consent to local camera processing for enrollment
														and presence checks.
													</label>
												)}
												<div className="actions">
													<button
														type="button"
														className="primary"
														disabled={
															unavailable || (!agreed && !local.consent)
														}
														onClick={() =>
															run(async () => {
																if (!local.consent)
																	await execute("set_consent", {
																		enabled: true,
																	});
																go(1);
																return "Consent recorded. Your camera is still off.";
															})
														}
													>
														Continue
														<ArrowRight />
													</button>
													<button
														type="button"
														onClick={() => navigate("Overview")}
													>
														Cancel
													</button>
												</div>
											</>
										)}
										{step === 1 && (
											<>
												<Fingerprint />
												<h2>
													{mac
														? "Verify with Touch ID or password"
														: "Verify with Windows"}
												</h2>
												<p>
													Test the {verifier} verification prompt before
													enrollment. A successful test cannot authorize a
													future change.
												</p>
												{!windows && !mac && (
													<p className="banner">
														Operating system verification is unavailable on this
														device. Enrollment remains blocked.
													</p>
												)}
												<div className="actions">
													<button
														type="button"
														disabled={!(windows || mac) || busy}
														className="primary"
														onClick={() =>
															run(async () => {
																await execute("test_verification", undefined);
																go(2);
																return mac
																	? "Verification test passed."
																	: "Windows verification test passed.";
															})
														}
													>
														{mac
															? "Verify with Touch ID or password"
															: "Verify with Windows"}
													</button>
													<button
														type="button"
														onClick={() => {
															notice("");
															go(0);
														}}
													>
														Review consent
													</button>
												</div>
											</>
										)}
										{step === 2 &&
											(native ? (
												<Enrollment
													run={run}
													busy={busy}
													done={() => navigate("Overview")}
													mac={mac}
													distribution={status.distribution}
												/>
											) : (
												<>
													<ScanFace />
													<h2>Enrollment is unavailable</h2>
													<p>
														Live capture and account recovery still need
														validation. No template has been created. Enrollment
														will require a new Windows prompt.
													</p>
													<button
														type="button"
														onClick={() => navigate("Overview")}
													>
														Return to overview
													</button>
												</>
											))}
									</section>
								</>
							)}
							{page === "Settings" && (
								<>
									{mac && (
										<CameraChoice status={status} busy={busy} run={run} />
									)}
									{mac && (
										<section className="card">
											<a href="./privacy.html">Privacy policy</a> ·{" "}
											<a href="./support.html">Mac support</a>
										</section>
									)}
									<section className="card">
										<h2>Absence profile</h2>
										<p>
											Choose how long the policy waits after losing sight of
											you. Protection uses it from the next time it starts.
										</p>
										<div className="choices">
											{(["strict", "balanced"] as const).map((profile) => (
												<button
													type="button"
													key={profile}
													aria-pressed={local.profile === profile}
													disabled={
														!(windows || mac) ||
														busy ||
														armed ||
														local.profile === profile
													}
													onClick={() => changeProfile(profile)}
												>
													<strong>
														{profile === "strict"
															? "Strict · default 0.5 s"
															: "Balanced · default 1.5 s"}
													</strong>
													{profile === "strict"
														? mac
															? "Continuous camera checks."
															: "Faster response to absence."
														: mac
															? "Camera off for 5 seconds after each solo match."
															: "More time for brief movements."}
												</button>
											))}
										</div>
										<h3 id="delay-title">Lock delay</h3>
										<p>
											How long you can be out of view before IDAR locks. Longer
											delays let IDAR check less often and use less battery, but
											leave your computer open for longer after you walk away.
										</p>
										<fieldset
											className="delays"
											aria-labelledby="delay-title"
											disabled={!(windows || mac) || busy || armed}
										>
											{DELAYS.map((ms) => (
												<label key={ms}>
													<input
														type="radio"
														name="lock-delay"
														aria-label={
															ms === defaultDelay
																? `${seconds(ms)}, profile default`
																: seconds(ms)
														}
														checked={delay === ms}
														onChange={() => changeDelay(ms)}
													/>
													{seconds(ms)}
													{ms === defaultDelay && <small>default</small>}
												</label>
											))}
										</fieldset>
										{mac && !strict && (
											<p>
												Balanced waits {seconds(delay)} after detecting absence.
												If you leave during a break, detection can take another
												5 seconds plus camera startup time. Checks stay
												continuous during meetings and while apps are hidden.
											</p>
										)}
										<small>
											Changing the profile, lock delay or startup setting
											requires {verifier} verification.
										</small>
									</section>
									<section className="card">
										<div className="row">
											<div>
												<h2>Launch at sign-in</h2>
												<p>
													{mac
														? "Start IDAR in the menu bar when you log in. macOS may open the dashboard and ask you to approve the login item in System Settings. If protection was on, it turns back on and must recognise you within 10 seconds."
														: "Start IDAR in the notification area when you sign in. If protection was on, it turns back on and must recognise you within 10 seconds."}
												</p>
												{mac && status.startupPending && (
													<p role="status">
														Approve IDAR in System Settings › General › Login
														Items. Return here to check the result.
													</p>
												)}
												{mac && status.legacyStartup && (
													<>
														<p>
															The previous login item is still installed. Verify
															to move it to macOS Login Items. The previous item
															stays in place until macOS confirms the change.
														</p>
														<button
															type="button"
															disabled={busy || status.startupPending}
															onClick={() =>
																run(async () => {
																	try {
																		await execute("set_startup", {
																			enabled: true,
																		});
																		return "Login item migrated.";
																	} catch (error) {
																		await refresh();
																		throw error;
																	}
																})
															}
														>
															Verify and migrate login item
														</button>
													</>
												)}
											</div>
											<button
												type="button"
												role="switch"
												aria-label="Launch at sign-in"
												aria-checked={
													status.startup === true &&
													(!status.startupPending ||
														status.legacyStartup === true)
												}
												disabled={busy || status.startup === null}
												onClick={() =>
													run(async () => {
														try {
															await execute("set_startup", {
																enabled: !status.startup,
															});
														} catch (error) {
															if (mac) await refresh();
															throw error;
														}
														return "Startup setting saved.";
													})
												}
											>
												{status.startupPending
													? "Remove pending item"
													: status.startup === null
														? "Unavailable"
														: status.startup
															? "On"
															: "Off"}
											</button>
										</div>
									</section>
									<ShieldSettings
										key={JSON.stringify(local.shield)}
										status={status}
										busy={busy}
										run={run}
									/>
								</>
							)}
							{page === "Activity" && (
								<>
									<section className="card">
										<div className="row">
											<label>
												Keep activity for{" "}
												<select
													disabled={!windows || busy}
													value={local.retentionDays}
													onChange={(e) => {
														const days = Number(e.target.value);
														run(async () => {
															await execute("set_retention", { days });
															return "Retention updated.";
														});
													}}
												>
													{[1, 7, 30, 90, 365].map((d) => (
														<option key={d} value={d}>
															{d} {d === 1 ? "day" : "days"}
														</option>
													))}
												</select>
											</label>
											<div className="actions">
												<button
													type="button"
													disabled={unavailable || !local.events.length}
													onClick={() =>
														run(
															async () =>
																`Saved activity to ${await execute("export_activity", undefined)}`,
														)
													}
												>
													<Download />
													Export
												</button>
												<button
													type="button"
													disabled={!windows || busy || !local.events.length}
													onClick={() => ask("clear_activity")}
												>
													<Trash2 />
													Clear
												</button>
											</div>
										</div>
										<p>
											Only timestamps and event codes are stored. Export
											replaces the previous local JSON export. Changing
											retention or clearing history requires {os}
											verification.
										</p>
									</section>
									{activity}
								</>
							)}
							{page === "Diagnostics" && (
								<>
									<section className="card">
										<div className="row">
											<h2>System checks</h2>
											<button type="button" onClick={refresh}>
												<RefreshCw />
												Refresh
											</button>
										</div>
										<dl>
											{Object.entries({
												"Desktop runtime": desktop
													? `IDAR ${status.version}`
													: "Browser preview",
												"System integration": mac
													? "macOS detected"
													: windows
														? "Windows detected"
														: "Unsupported platform",
												"Camera consent": local.consent
													? "Recorded"
													: "Not granted",
												"Camera stream": status.cameraActive ? "Active" : "Off",
												...(mac
													? {
															"Accessibility for locking": status.lockAccess
																? "Allowed"
																: "Not granted to this app",
														}
													: {}),
												...(mac && status.recognitionProfile
													? {
															"Recognition profile": status.recognitionProfile,
															"Template storage": status.distribution
																? "Data protection Keychain"
																: "Login Keychain",
														}
													: {}),
												"Recognition models": live
													? `Loaded · match threshold ${live.threshold}${status.distribution ? "" : " (uncalibrated)"}`
													: "Not loaded",
												"Passive liveness": !live
													? "Unavailable in this build"
													: live.liveness
														? "On"
														: "Unavailable · monitoring without liveness checks",
												"Automatic locking": live
													? `${live.dryRun ? "Dry run" : "Real lock"} · ${live.state}`
													: "Off",
												"Last owner verification": ago(live?.lastOwnerMs),
											}).map(([term, value]) => (
												<div key={term}>
													<dt>{term}</dt>
													<dd>{value}</dd>
												</div>
											))}
										</dl>
									</section>
									<section className="card">
										<h2>Test the lock policy</h2>
										<p>
											Simulate an owner leaving with the {local.profile}{" "}
											profile. The test uses synthetic observations, a virtual
											clock and a mock lock. It never starts the camera or locks
											this computer.
										</p>
										<button
											type="button"
											className="primary"
											disabled={unavailable}
											onClick={simulate}
										>
											<Play />
											Run simulation
										</button>
									</section>
								</>
							)}
							{page === "Recovery" && (
								<section className="card prose">
									<ShieldOff />
									<h2>Keep access to your computer</h2>
									<p>
										Use {os} sign-in to unlock your session. IDAR cannot sign
										you in or reset your OS credentials.
									</p>
									<h3>If verification fails</h3>
									<p>
										Sign in to {os}, check your sign-in options and retry
										verification in Setup. If the prompt is unavailable,
										protected changes stay blocked.
									</p>
									<h3>Camera and enrollment</h3>
									<p>
										{mac &&
											"Turn protection off before making changes. Reconnect a missing camera or select another in Settings. Replace an unreadable enrollment in Setup after verification. "}
										You can withdraw consent in Setup, and delete your
										enrollment there after verification. Do not delete the app
										data folder to recover access.
									</p>
									<button type="button" onClick={() => navigate("Setup")}>
										Review setup
										<ChevronRight />
									</button>
								</section>
							)}
							{page === "About" && (
								<section className="card prose about">
									<img src="/facesentinel.svg" width="56" height="56" alt="" />
									<h2>IDAR</h2>
									<p>
										Is Desk Auth Risk locks your computer when you step away. It
										recognizes you with the camera on this computer only.
									</p>
									<dl>
										<div>
											<dt>Version</dt>
											<dd>{status.version}</dd>
										</div>
										<div>
											<dt>Edition</dt>
											<dd>
												{!desktop
													? "Browser preview"
													: status.store
														? "Mac App Store"
														: mac
															? status.distribution
																? "macOS"
																: "macOS development build"
															: windows
																? "Windows"
																: "Preview build"}
											</dd>
										</div>
										<div>
											<dt>Network</dt>
											<dd>
												{status.store
													? "Face checks stay on this Mac. Apple handles subscription checks and purchases."
													: "Offline only. IDAR never connects to the internet."}
											</dd>
										</div>
										<div>
											<dt>Face data</dt>
											<dd>Stays encrypted on this computer</dd>
										</div>
									</dl>
									<h3>Updates</h3>
									<p>
										{status.store
											? "Updates for IDAR arrive through the Mac App Store."
											: "IDAR does not check for updates itself, so it stays offline. Check for updates opens the IDAR updates page in your browser."}
									</p>
									<div className="actions">
										<button
											type="button"
											className="primary"
											disabled={!desktop || busy}
											onClick={checkUpdates}
										>
											<ExternalLink />
											{status.store
												? "Open App Store updates"
												: "Check for updates"}
										</button>
										<a href="./support.html">Support</a>
										<a href="./privacy.html">Privacy policy</a>
									</div>
								</section>
							)}
						</>
					)}
				</div>
			</main>
			<dialog
				ref={reopenDialog}
				aria-labelledby="reopen-title"
				onCancel={() => promptReopen(false)}
			>
				<h2 id="reopen-title">Reopen IDAR?</h2>
				<p>
					{status?.lockAccess
						? "Accessibility access is active. You can continue without reopening IDAR."
						: "Enable IDAR in System Settings › Privacy & Security › Accessibility. If you already enabled it, quit and reopen IDAR to refresh access."}
				</p>
				{remembered && (
					<p>Saved protection will try to start again when IDAR reopens.</p>
				)}
				{armed && <p>Turn off protection before reopening IDAR.</p>}
				<div className="actions">
					<button type="button" onClick={() => promptReopen(false)}>
						{status?.lockAccess ? "Continue" : "Later"}
					</button>
					<button
						type="button"
						className="primary"
						disabled={unavailable || armed || !status}
						onClick={() => {
							promptReopen(false);
							run(async () => {
								await execute("reopen_after_accessibility", undefined);
								return "Reopening IDAR…";
							});
						}}
					>
						Quit &amp; Reopen
					</button>
				</div>
			</dialog>
			<dialog
				ref={dialog}
				aria-labelledby="question"
				onCancel={() => ask(null)}
			>
				<h2 id="question">
					{confirm === "lock_now"
						? "Lock this computer now?"
						: "Clear local activity?"}
				</h2>
				<p>
					{confirm === "lock_now"
						? mac
							? "macOS will lock your screen. Sign in to macOS to return."
							: "Windows will lock your current session. Sign in through Windows to return."
						: "This removes all activity entries from the app. Existing exports stay on disk."}
				</p>
				<div className="actions">
					<button type="button" onClick={() => ask(null)}>
						Cancel
					</button>
					<button
						type="button"
						className="primary"
						onClick={() => {
							const cmd = confirm;
							ask(null);
							if (cmd)
								run(
									async () => {
										await execute(cmd, undefined);
										return cmd === "lock_now"
											? mac
												? "Lock shortcut sent to macOS."
												: "Request sent to Windows. Lock confirmation is unavailable here."
											: "Activity cleared.";
									},
									mac && cmd === "lock_now",
								);
						}}
					>
						{" "}
						{confirm === "lock_now" ? "Lock now" : "Clear activity"}
					</button>
				</div>
			</dialog>
		</div>
	);
}
