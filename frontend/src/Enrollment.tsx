import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Channel, invoke } from "@tauri-apps/api/core";
import {
	Check,
	ChevronUp,
	FolderOpen,
	ScanFace,
	Trash2,
	X,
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
	resting?: boolean;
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

/** Where each step sits on the ring, as [start, share] of the whole scan. */
const SPAN: Record<Step, [number, number]> = {
	position: [0, 0],
	center: [0, 0.1],
	leftToRight: [0.1, 0.3],
	rightToLeft: [0.4, 0.3],
	bottomToTop: [0.7, 0.3],
	finish: [1, 0],
	done: [1, 0],
};
const TICKS = 72;

/**
 * What to do now, and which way the chevrons point, in mirrored screen
 * space. `side` is where the chevrons sit; `flow` is the way they march.
 */
function cue(step: Step, armed: boolean) {
	switch (step) {
		case "leftToRight":
			return armed
				? {
						text: "Slowly turn your head to the right",
						side: "right",
						flow: "right",
					}
				: { text: "Turn your head to the left", side: "left", flow: "left" };
		case "rightToLeft":
			return armed
				? {
						text: "Slowly turn your head to the left",
						side: "left",
						flow: "left",
					}
				: { text: "Turn your head to the right", side: "right", flow: "right" };
		case "bottomToTop":
			return armed
				? {
						text: "Slowly raise your head and look up",
						side: "top",
						flow: "up",
					}
				: {
						text: "Lower your chin and look down",
						side: "bottom",
						flow: "down",
					};
		case "center":
			return { text: "Look straight ahead and hold still", side: "", flow: "" };
		case "finish":
			return { text: "Look straight ahead. Almost done", side: "", flow: "" };
		case "done":
			return { text: "Scan complete", side: "", flow: "" };
		default:
			return { text: "Fit your face inside the circle", side: "", flow: "" };
	}
}

/** The tick ring around the lens; lit ticks show how much of the scan is done. */
function Ring({ value }: { value: number }) {
	const lit = Math.round(value * TICKS);
	return (
		<svg className="ring" viewBox="0 0 200 200" aria-hidden="true">
			{Array.from({ length: TICKS }, (_, i) => {
				const a = (i / TICKS) * Math.PI * 2 - Math.PI / 2;
				const [c, s] = [Math.cos(a), Math.sin(a)];
				return (
					<line
						// biome-ignore lint/suspicious/noArrayIndexKey: fixed ticks
						key={i}
						className={i < lit ? "lit" : undefined}
						style={{ transitionDelay: `${(i % 6) * 18}ms` }}
						x1={100 + c * 88}
						y1={100 + s * 88}
						x2={100 + c * 97}
						y2={100 + s * 97}
					/>
				);
			})}
		</svg>
	);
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
	// The lens and ring show when a face is found, so no boxes are drawn.
	ctx.putImageData(new ImageData(frame.pixels, frame.w, frame.h), 0, 0);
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
	const success = enrolledNow && report?.enrolled === true;
	const staged = capturing || ready || success;
	const cancel = useRef(() => {});
	cancel.current = () => {
		if (success) {
			setEnrolledNow(false);
			done();
		} else
			void act("cancel_enrollment", "Enrollment canceled. Nothing was saved.");
	};
	// The scan fills the window: no page scroll behind it, Escape leaves.
	useEffect(() => {
		if (!staged) return;
		const overflow = document.body.style.overflow;
		document.body.style.overflow = "hidden";
		const key = (e: KeyboardEvent) => {
			if (e.key === "Escape") cancel.current();
		};
		window.addEventListener("keydown", key);
		return () => {
			document.body.style.overflow = overflow;
			window.removeEventListener("keydown", key);
		};
	}, [staged]);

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
	if (staged) {
		const step: Step =
			ready || success ? "done" : (guide?.step ?? report.step ?? "position");
		const positioning = step === "position";
		const faces = guide?.faces ?? 0;
		const resting = guide?.resting ?? false;
		const { text, side, flow } = cue(step, guide?.armed ?? false);
		const current = SWEEPS.findIndex((s) => s.step === step);
		const [from, share] = SPAN[step];
		const value = from + share * (guide?.progress ?? 0);
		const next = SWEEPS[current + 1]?.label;
		const instruction = success
			? "Face enrolled successfully"
			: ready
				? busy
					? "Saving your face"
					: "Scan complete"
				: resting
					? step === "center"
						? "Good. Now follow the arrows"
						: next
							? `Done. Next: ${next.toLowerCase()}`
							: "Done"
					: text;
		const detail = success
			? `IDAR now recognizes you. Your face templates are stored in ${store} on this computer.`
			: ready
				? busy
					? `Confirm with ${verifier} to store your face templates in ${store}.`
					: `Save your face to finish. You will be asked for ${verifier}.`
				: positioning
					? faces === 1
						? "Good light, face the camera, then press Start."
						: faces > 1
							? "Make sure only your face is in view."
							: "Move into view of the camera."
					: report.hint && report.hint !== `${text}.` && !resting
						? report.hint
						: "Move slowly and keep your face inside the circle.";
		const state = success
			? "success"
			: ready
				? "saving"
				: faces === 1
					? "found"
					: guide
						? "lost"
						: "waiting";
		return (
			<>
				<ScanFace />
				<h2>Scanning your face</h2>
				{createPortal(
					<div
						className={`scan-stage ${state}${resting ? " resting" : ""}`}
						role="dialog"
						aria-modal="true"
						aria-label="Face scan"
					>
						<header>
							{!success && (
								<button
									type="button"
									className="soft"
									onClick={() => cancel.current()}
								>
									<X />
									Cancel
								</button>
							)}
						</header>
						<div className="lens-wrap">
							<Ring value={success || ready ? 1 : value} />
							<div className="lens">
								{ready || success ? (
									<div className="seal">
										<Check className="tick" />
									</div>
								) : (
									<canvas
										ref={canvas}
										width={320}
										height={240}
										role="img"
										aria-label="Live camera preview"
									/>
								)}
							</div>
							{side && !resting && (
								<div
									className={`chevrons at-${side} flow-${flow}`}
									aria-hidden="true"
								>
									<ChevronUp className="chev" />
									<ChevronUp className="chev" />
									<ChevronUp className="chev" />
								</div>
							)}
						</div>
						<footer>
							<p key={instruction} className="instruction" aria-live="polite">
								{instruction}
							</p>
							<p className="detail">{detail}</p>
							{!positioning && !success && (
								<ol className="scan-steps" aria-label="Scan steps">
									{SWEEPS.map((s, i) => {
										const done =
											step === "finish" ||
											step === "done" ||
											(current >= 0 && i < current) ||
											(i === current && resting);
										return (
											<li
												key={s.step}
												className={
													done ? "done" : i === current ? "active" : undefined
												}
											>
												<span className="dot">{done ? <Check /> : null}</span>
												{s.label}
											</li>
										);
									})}
								</ol>
							)}
							<div className="stage-actions">
								{positioning && (
									<button
										type="button"
										className="go"
										disabled={busy || (guide !== undefined && faces !== 1)}
										onClick={scan}
									>
										Start
									</button>
								)}
								{ready && !busy && (
									<>
										<button type="button" className="go" onClick={save}>
											Verify and save
										</button>
										<button
											type="button"
											className="soft"
											onClick={() =>
												act(
													"cancel_enrollment",
													"Samples discarded. Nothing was saved.",
												)
											}
										>
											Discard
										</button>
									</>
								)}
								{success && (
									<button
										type="button"
										className="go"
										onClick={() => cancel.current()}
									>
										Done
									</button>
								)}
							</div>
						</footer>
					</div>,
					document.body,
				)}
			</>
		);
	}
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
