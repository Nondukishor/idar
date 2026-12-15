import { useCallback, useEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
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

/**
 * Frame layout (little-endian): width u16, height u16, box count u8, then
 * x, y, w, h as u16 per detected face, then RGBA pixels.
 */
export function parseFrame(data: unknown) {
	const buffer =
		data instanceof ArrayBuffer
			? data
			: data instanceof Uint8Array
				? data.slice().buffer
				: Array.isArray(data)
					? new Uint8Array(data).buffer
					: null;
	if (!buffer || buffer.byteLength < 5) return null;
	const view = new DataView(buffer);
	const w = view.getUint16(0, true);
	const h = view.getUint16(2, true);
	const count = view.getUint8(4);
	const offset = 5 + count * 8;
	if (!w || !h || buffer.byteLength !== offset + w * h * 4) return null;
	const boxes = Array.from({ length: count }, (_, i) =>
		[0, 2, 4, 6].map((k) => view.getUint16(5 + i * 8 + k, true)),
	);
	return { w, h, boxes, pixels: new Uint8ClampedArray(buffer, offset) };
}

function draw(canvas: HTMLCanvasElement | null, data: unknown) {
	const frame = parseFrame(data);
	const ctx = canvas?.getContext("2d");
	if (!canvas || !frame || !ctx) return;
	if (canvas.width !== frame.w) canvas.width = frame.w;
	if (canvas.height !== frame.h) canvas.height = frame.h;
	ctx.putImageData(new ImageData(frame.pixels, frame.w, frame.h), 0, 0);
	// Green for exactly one face, amber when more than one is in view.
	ctx.lineWidth = 3;
	ctx.strokeStyle = frame.boxes.length === 1 ? "#2ee6a6" : "#ffb020";
	for (const [x, y, bw, bh] of frame.boxes) ctx.strokeRect(x, y, bw, bh);
}

/**
 * Enrollment on macOS or Windows. Every protected step asks for Touch ID or
 * the password, or Windows Hello / PIN.
 */
export function Enrollment({
	run,
	busy,
	done,
	mac,
	distribution,
}: {
	run: Run;
	busy: boolean;
	done: () => void;
	mac: boolean;
	distribution?: boolean;
}) {
	const store = mac
		? distribution
			? "the data protection Keychain"
			: "your login keychain"
		: "a file encrypted for your Windows account";
	const verifier = mac
		? "Touch ID or your password"
		: "Windows Hello or your PIN";
	const [report, set] = useState<Report>();
	const canvas = useRef<HTMLCanvasElement>(null);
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
	// Leaving Setup ends any in-flight Mac capture and discards unsaved samples.
	useEffect(() => {
		if (!mac) return;
		window.addEventListener("focus", load);
		return () => {
			window.removeEventListener("focus", load);
			void invoke("cancel_enrollment").catch(() => {});
		};
	}, [mac, load]);
	const capturing = report?.phase === "capturing";
	useEffect(() => {
		if (!capturing) return;
		const timer = window.setInterval(load, 400);
		return () => window.clearInterval(timer);
	}, [capturing, load]);
	const start = () =>
		run(async () => {
			const preview = new Channel<unknown>((frame) =>
				draw(canvas.current, frame),
			);
			try {
				await invoke("begin_enrollment", { preview });
				return "Verified. Capturing samples. Look at the camera.";
			} finally {
				await load();
			}
		});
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
			{mac
				? distribution
					? "Each sample must pass a liveness check. Choose a camera in Settings if you have more than one."
					: "Each sample must pass a liveness check. Thresholds are still experimental. Choose a camera in Settings if you have more than one."
				: "Development build: the liveness check is off and thresholds are not calibrated. A photo or video of you might pass. Protection stays off."}
		</p>
	);
	if (report.missing.length && (!mac || !report.enrolled))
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
				<p>
					The camera is on. The preview stays on this screen and nothing is
					saved while capturing.
				</p>
				<div className="preview">
					<canvas
						ref={canvas}
						width={320}
						height={240}
						role="img"
						aria-label="Live camera preview"
					/>
					<div className="guide" aria-hidden="true" />
					<span className="live">Live</span>
				</div>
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
					stores the face templates in {store}, and it asks you to verify again.
				</p>
				{caveat}
				<div className="actions">
					<button
						type="button"
						className="primary"
						disabled={busy}
						onClick={() =>
							act("commit_enrollment", `Enrollment saved to ${store}.`)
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
					? `Templates for one face are stored in ${store} on this computer. Replacing or deleting them requires ${verifier}.`
					: `After you verify with ${verifier}, FaceSentinel turns on the camera and collects ${report.target} samples. Face the camera in good light and turn your head slightly. The camera turns off when capture ends.`}
			</p>
			{mac && report.missing.length > 0 && (
				<p role="alert">
					Replace the missing model files before enrolling again. You can still
					delete your enrollment.
				</p>
			)}
			{caveat}
			<div className="actions">
				<button
					type="button"
					className="primary"
					disabled={busy || (mac && report.missing.length > 0)}
					onClick={start}
				>
					{report.enrolled ? "Replace enrollment" : "Verify and start"}
				</button>
				{report.enrolled && (
					<button
						type="button"
						disabled={busy}
						onClick={() => act("delete_enrollment", "Enrollment deleted.")}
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
