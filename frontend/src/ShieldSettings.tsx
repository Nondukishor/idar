import { useState } from "react";
import { desktop, execute, listApps, type Status } from "./api";

export function ShieldSettings({
	status,
	busy,
	run,
}: {
	status: Status;
	busy: boolean;
	run: (action: () => Promise<string>) => Promise<void>;
}) {
	const saved = status.local.shield;
	const [apps, select] = useState(saved.apps);
	const [available, list] = useState<string[]>([]);
	const [consent, agree] = useState(false);
	const [confirmMs, confirm] = useState(saved.confirmMs);
	const [restoreMs, restore] = useState(saved.restoreMs);
	const [minutes, duration] = useState(15);
	const active = status.meetingSeconds > 0;
	const mac = status.platform === "macos";
	const selectable = status.windows || mac;
	const locked = busy || !selectable || active || (mac && status.armed);
	const meetingReady = mac
		? status.armed && status.monitor?.state === "verified"
		: status.windows;
	const strict = status.local.profile === "strict";
	return (
		<>
			<section className="card shield-settings">
				<h2>Privacy shield</h2>
				<p>
					{mac
						? "An additional face can indicate a bystander. Balanced hides whole apps until you are verified alone again. Strict and an empty selection request a lock."
						: "Simulation only. Balanced covers selected apps. Strict and an empty selection request a lock."}
				</p>
				<p>
					{mac
						? "Hidden apps may still appear in the Dock, app switcher or screen sharing. Dry runs simulate hiding."
						: "Covers may leave screenshots, screen shares, thumbnails and remote sessions exposed."}
				</p>
				{mac && status.armed && (
					<p>Turn off protection to edit these settings.</p>
				)}
				<div className="actions">
					<button
						type="button"
						disabled={locked}
						onClick={() =>
							run(async () => {
								const paths = await listApps();
								list(paths);
								return paths.length
									? "Choose up to 16 apps."
									: "No supported apps found.";
							})
						}
					>
						List open apps
					</button>
					<span>
						{selectable
							? `${apps.length} selected`
							: "App selection requires Windows or macOS."}
					</span>
				</div>
				<div className="app-list">
					{[...new Set([...saved.apps, ...available])].map((path) => (
						<label key={path}>
							<input
								type="checkbox"
								disabled={locked || (!apps.includes(path) && apps.length >= 16)}
								checked={apps.includes(path)}
								onChange={(e) => {
									agree(false);
									select(
										e.target.checked
											? [...apps, path]
											: apps.filter((p) => p !== path),
									);
								}}
							/>
							{path}
						</label>
					))}
				</div>
				<div className="actions">
					<label>
						Confirm after{" "}
						<select
							disabled={locked}
							value={confirmMs}
							onChange={(e) => confirm(Number(e.target.value))}
						>
							{[100, 300, 500, 1000, 2000].map((ms) => (
								<option key={ms} value={ms}>
									{ms} ms
								</option>
							))}
						</select>
					</label>
					<label>
						Restore after{" "}
						<select
							disabled={locked}
							value={restoreMs}
							onChange={(e) => restore(Number(e.target.value))}
						>
							{[250, 500, 1000, 2000, 5000].map((ms) => (
								<option key={ms} value={ms}>
									{ms} ms
								</option>
							))}
						</select>{" "}
						alone and verified
					</label>
				</div>
				{apps.length > 0 && (
					<label>
						<input
							type="checkbox"
							checked={consent}
							disabled={locked}
							onChange={(e) => agree(e.target.checked)}
						/>
						{status.windows
							? "I agree to store these executable paths locally and allow covers over their windows."
							: "I agree to store these app paths locally and allow FaceSentinel to hide these apps."}
					</label>
				)}
				<div className="actions">
					<button
						type="button"
						disabled={locked || (apps.length > 0 && !consent)}
						onClick={() =>
							run(async () => {
								await execute("set_shield", {
									prefs: { apps, confirmMs, restoreMs },
									consent,
								});
								agree(false);
								return mac
									? "Privacy settings saved. They apply when protection starts."
									: "Privacy settings saved. Monitoring remains off.";
							})
						}
					>
						Verify and save
					</button>
					<button
						type="button"
						disabled={!desktop || busy}
						onClick={() =>
							run(async () =>
								String(await execute("simulate_shield", undefined)),
							)
						}
					>
						Simulate saved settings
					</button>
				</div>
			</section>
			<section className="card">
				<h2>{mac ? "Meeting mode" : "Meeting simulation"}</h2>
				<p>
					{mac
						? "With Balanced and a saved app, start a meeting while verified. Touch ID or your password pauses app hiding only. Owner absence, spoof and camera failure checks continue."
						: "Requires Balanced and a saved app. Windows verification temporarily pauses bystander covers. Owner absence still triggers a simulated lock."}
				</p>
				<div className="actions">
					{active ? (
						<strong>
							{Math.floor(status.meetingSeconds / 60)}:
							{String(status.meetingSeconds % 60).padStart(2, "0")} remaining
						</strong>
					) : (
						<label>
							Duration{" "}
							<select
								disabled={busy || !meetingReady}
								value={minutes}
								onChange={(e) => duration(Number(e.target.value))}
							>
								{[1, 15, 30, 60].map((n) => (
									<option key={n} value={n}>
										{n} min
									</option>
								))}
							</select>
						</label>
					)}
					<button
						type="button"
						disabled={
							busy ||
							(!active && (!meetingReady || strict || !saved.apps.length))
						}
						onClick={() =>
							run(async () => {
								await execute("set_meeting", { minutes: active ? 0 : minutes });
								return active
									? "Meeting ended."
									: mac
										? "Meeting started. Owner checks continue."
										: "Meeting simulation started.";
							})
						}
					>
						{active ? "End meeting" : "Verify and start meeting"}
					</button>
				</div>
			</section>
		</>
	);
}
