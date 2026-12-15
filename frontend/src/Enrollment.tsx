import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
	Camera,
	CircleCheck,
	FolderOpen,
	ScanFace,
	Trash2,
} from "lucide-react";

type Phase = "idle" | "capturing" | "ready" | "failed";
type Report = {
	supported: boolean;
	enrolled: boolean | null;
	modelDir: string | null;
	missing: string[];
	phase: Phase;
	samples: number;
	target: number;
	hint: string | null;
};
type Run = (action: () => Promise<string>) => Promise<void>;

/** macOS enrollment. Every protected step asks for Touch ID or the password. */
export function Enrollment({
	run,
	busy,
	done,
}: {
	run: Run;
	busy: boolean;
	done: () => void;
}) {
	const [report, set] = useState<Report>();
	const load = useCallback(async () => {
		try {
			set(await invoke<Report>("enrollment_status"));
		} catch {
			set(undefined);
		}
	}, []);
	useEffect(() => {
		load();
	}, [load]);
	const capturing = report?.phase === "capturing";
	useEffect(() => {
		if (!capturing) return;
		const timer = window.setInterval(load, 400);
		return () => window.clearInterval(timer);
	}, [capturing, load]);
	const act = (name: string, text: string) =>
		run(async () => {
			try {
				await invoke(name);
				return text;
			} finally {
				await load();
			}
		});

	if (!report)
		return (
			<>
				<ScanFace />
				<h2>Checking enrollment…</h2>
			</>
		);
	if (!report.supported)
		return (
			<>
				<ScanFace />
				<h2>Enrollment is unavailable</h2>
				<p>Enrollment in the app is not available on this platform yet.</p>
			</>
		);
	const caveat = (
		<p className="banner">
			Development build: the liveness check is off and thresholds are not
			calibrated. A photo or video of you might pass. Protection stays off.
		</p>
	);
	if (report.missing.length)
		return (
			<>
				<FolderOpen />
				<h2>Add the face models</h2>
				<p>
					Place these files in{" "}
					<code>{report.modelDir ?? "the app folder"}</code>. Each model is
					checked against its pinned SHA-256 before use. Use the ONNX Runtime
					CPU build for your Mac (tested with 1.23.2).
				</p>
				<ul>
					{report.missing.map((f) => (
						<li key={f}>
							<code>{f}</code>
						</li>
					))}
				</ul>
				<div className="actions">
					<button type="button" disabled={busy} onClick={load}>
						Check again
					</button>
				</div>
			</>
		);
	if (report.phase === "capturing")
		return (
			<>
				<Camera />
				<h2>Capturing samples</h2>
				<p>The camera is on. Nothing is shown or saved while capturing.</p>
				<progress
					max={report.target}
					value={report.samples}
					aria-label="Samples collected"
				/>
				<p aria-live="polite">
					{report.samples} of {report.target} samples. {report.hint ?? ""}
				</p>
				<div className="actions">
					<button
						type="button"
						onClick={() => act("cancel_enrollment", "Enrollment canceled.")}
					>
						Cancel
					</button>
				</div>
			</>
		);
	if (report.phase === "ready")
		return (
			<>
				<CircleCheck />
				<h2>Save your enrollment</h2>
				<p>
					{report.samples} samples were collected and the camera is off. Saving
					stores the face templates in your login keychain, and it asks you to
					verify again.
				</p>
				{caveat}
				<div className="actions">
					<button
						type="button"
						className="primary"
						disabled={busy}
						onClick={() =>
							act(
								"commit_enrollment",
								"Enrollment saved to your login keychain.",
							)
						}
					>
						Verify and save
					</button>
					<button
						type="button"
						disabled={busy}
						onClick={() =>
							act("cancel_enrollment", "Samples discarded. Nothing was saved.")
						}
					>
						Discard
					</button>
				</div>
			</>
		);
	return (
		<>
			<ScanFace />
			<h2>{report.enrolled ? "Your face is enrolled" : "Enroll your face"}</h2>
			{report.phase === "failed" && report.hint && (
				<p className="banner" role="alert">
					{report.hint}
				</p>
			)}
			<p>
				{report.enrolled
					? "Templates for one face are stored in your login keychain on this Mac. Replacing or deleting them requires Touch ID or your password."
					: `After you verify with Touch ID or your password, FaceSentinel turns on the camera and collects ${report.target} samples. Face the camera in good light and turn your head slightly. The camera turns off when capture ends.`}
			</p>
			{caveat}
			<div className="actions">
				<button
					type="button"
					className="primary"
					disabled={busy}
					onClick={() =>
						act(
							"begin_enrollment",
							"Verified. Capturing samples. Look at the camera.",
						)
					}
				>
					{report.enrolled ? "Replace enrollment" : "Verify and start"}
				</button>
				{report.enrolled && (
					<button
						type="button"
						disabled={busy}
						onClick={() =>
							act("delete_enrollment", "Enrollment deleted from your keychain.")
						}
					>
						<Trash2 />
						Delete enrollment
					</button>
				)}
				<button type="button" onClick={done}>
					Return to overview
				</button>
			</div>
		</>
	);
}
