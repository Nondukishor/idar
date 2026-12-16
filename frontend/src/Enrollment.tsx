import { useCallback, useEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import {
	ArrowDown,
	ArrowLeft,
	ArrowRight,
	ArrowUp,
	Camera,
	Check,
	CircleCheck,
	FolderOpen,
	ScanFace,
	Trash2,
} from "lucide-react";

type Phase = "idle" | "capturing" | "ready" | "failed";
type Step =
	| "position"
	| "center"
	| "leftToRight"
	| "rightToLeft"
	| "bottomToTop"
	| "finish"
	| "done";
type Report = {
	supported: boolean;
	enrolled: boolean | null;
	modelDir: string | null;
	missing: string[];
	phase: Phase;
	step?: Step;
	samples: number;
	target: number;
	hint: string | null;
};
type Run = (action: () => Promise<string>) => Promise<void>;
/** Scan guide state sent with the preview frames. */
type Guide = {
	step: Step;
	armed: boolean;
	progress: number;
	samples: number;
	target: number;
	faces: number;
};

const SWEEPS: { step: Step; label: string }[] = [
	{ step: "leftToRight", label: "Left to right" },
	{ step: "rightToLeft", label: "Right to left" },
	{ step: "bottomToTop", label: "Bottom to top" },
];

function isGuide(data: unknown): data is Guide {
	return (
		typeof data === "object" &&
		data !== null &&
		!(data instanceof ArrayBuffer) &&
		!ArrayBuffer.isView(data) &&
		!Array.isArray(data) &&
		typeof (data as Guide).step === "string"
	);
}

/** The direction cue over the preview, in mirrored screen space. */
function cue(step: Step, armed: boolean) {
	switch (step) {
		case "leftToRight":
			return armed
				? {
						Icon: ArrowRight,
						text: "Slowly turn your head to the right",
						move: "right",
					}
				: {
						Icon: ArrowLeft,
						text: "Turn your head to the left",
						move: "hold-left",
					};
		case "rightToLeft":
			return armed
				? {
						Icon: ArrowLeft,
						text: "Slowly turn your head to the left",
						move: "left",
					}
				: {
						Icon: ArrowRight,
						text: "Turn your head to the right",
						move: "hold-right",
					};
		case "bottomToTop":
			return armed
				? {
						Icon: ArrowUp,
						text: "Slowly raise your head and look up",
						move: "up",
					}
				: {
						Icon: ArrowDown,
						text: "Lower your chin and look down",
						move: "hold-down",
					};
		case "center":
			return {
				Icon: null,
				text: "Look straight at the camera and hold still",
				move: "",
			};
		case "finish":
			return {
				Icon: null,
				text: "Look straight at the camera. Almost done",
				move: "",
			};
		case "done":
			return { Icon: null, text: "Scan complete", move: "" };
		default:
			return { Icon: null, text: "Center your face in the oval", move: "" };
	}
}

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
	const [guide, setGuide] = useState<Guide>();
	const [enrolledNow, setEnrolledNow] = useState(false);
	const saving = useRef(false);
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
			setGuide(undefined);
			setEnrolledNow(false);
			saving.current = false;
			const preview = new Channel<unknown>((message) =>
				isGuide(message) ? setGuide(message) : draw(canvas.current, message),
			);
			try {
				await invoke("begin_enrollment", { preview });
				return "Camera is on. Center your face, then press Start.";
			} finally {
				await load();
			}
		});
	const scan = () =>
		run(async () => {
			try {
				await invoke("start_enrollment_scan");
				return "Scanning. Follow the arrows on the preview.";
			} finally {
				await load();
			}
		});
	const save = useCallback(
		() =>
			run(async () => {
				try {
					await invoke("commit_enrollment");
					setEnrolledNow(true);
					return "Your face was enrolled successfully.";
				} finally {
					await load();
				}
			}),
		[run, load],
	);
	// When the scan finishes, save right away; the save asks to verify again.
	const ready = report?.phase === "ready";
	useEffect(() => {
		if (!ready || saving.current) return;
		saving.current = true;
		void save();
	}, [ready, save]);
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
	if (report.phase === "capturing") {
		const step = guide?.step ?? report.step ?? "position";
		const positioning = step === "position";
		const faces = guide?.faces ?? 0;
		const { Icon, text, move } = cue(step, guide?.armed ?? false);
		const current = SWEEPS.findIndex((s) => s.step === step);
		const finished = step === "finish" || step === "done";
		const samples = guide?.samples ?? report.samples;
		const progress = positioning ? 0 : (guide?.progress ?? 0);
		const detail =
			report.hint && !report.hint.startsWith(text) ? report.hint : null;
		return (
			<>
				<Camera />
				<h2>{positioning ? "Position your face" : "Scanning your face"}</h2>
				<p>
					{positioning
						? "Center your face in the oval in good light. When you are ready, press Start and follow the arrows. Nothing is saved while the camera is on."
						: "Move your head slowly in the direction of the arrow. Keep your face inside the oval."}
				</p>
				<div className={`preview scan${move ? ` move-${move}` : ""}`}>
					<canvas
						ref={canvas}
						width={320}
						height={240}
						role="img"
						aria-label="Live camera preview"
					/>
					<div
						className={`guide${faces === 1 ? " found" : ""}`}
						aria-hidden="true"
					/>
					{Icon && (
						<div className="cue" aria-hidden="true">
							<Icon />
						</div>
					)}
					<span className="live">Live</span>
				</div>
				<p className="instruction" aria-live="polite">
					{text}
				</p>
				{detail && <p className="hint">{detail}</p>}
				{!positioning && (
					<>
						<ol className="scan-steps" aria-label="Scan steps">
							{SWEEPS.map((s, i) => {
								const state =
									finished || (current >= 0 && i < current)
										? "done"
										: i === current
											? "active"
											: "pending";
								return (
									<li key={s.step} className={state}>
										<span className="dot">
											{state === "done" ? <Check /> : i + 1}
										</span>
										{s.label}
									</li>
								);
							})}
						</ol>
						<progress
							max={1}
							value={progress}
							aria-label="Progress of this step"
						/>
					</>
				)}
				<p className="samples">
					{samples} of {report.target} samples captured
				</p>
				<div className="actions">
					{positioning && (
						<button
							type="button"
							className="primary"
							disabled={busy || (guide !== undefined && faces !== 1)}
							onClick={scan}
						>
							<ScanFace />
							Start
						</button>
					)}
					<button
						type="button"
						onClick={() => act("cancel_enrollment", "Enrollment canceled.")}
					>
						Cancel
					</button>
				</div>
			</>
		);
	}
	if (report.phase === "ready")
		return (
			<>
				<CircleCheck />
				<h2>Scan complete. Save your face</h2>
				<p>
					Your face was scanned and the camera is off. Saving stores the face
					templates in {store}, and it asks you to verify with {verifier} again.
				</p>
				{caveat}
				<div className="actions">
					<button
						type="button"
						className="primary"
						disabled={busy}
						onClick={save}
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
	if (enrolledNow && report.enrolled)
		return (
			<>
				<div className="success" aria-hidden="true">
					<Check />
				</div>
				<h2>Face enrolled successfully</h2>
				<p>
					IDAR now recognizes your face. The templates are stored in {store} on
					this computer, and the camera is off.
				</p>
				<div className="actions">
					<button type="button" className="primary" onClick={done}>
						Done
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
					: `After you verify with ${verifier}, IDAR turns on the camera so you can center your face. Press Start, then turn your head left to right, right to left, and finally from down to up. The camera turns off when the scan ends.`}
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
