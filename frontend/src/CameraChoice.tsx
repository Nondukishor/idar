import { useState } from "react";
import { execute, listCameras, type Status } from "./api";

export function CameraChoice({
	status,
	busy,
	run,
}: {
	status: Status;
	busy: boolean;
	run: (action: () => Promise<string>) => Promise<void>;
}) {
	const [devices, setDevices] = useState<[string, string][]>();
	const [choice, choose] = useState("");
	const saved = status.local.cameraId;
	const blocked = busy || status.armed || !status.local.consent;
	const missing = saved && devices && !devices.some(([id]) => id === saved);
	return (
		<section className="card">
			<h2>Camera</h2>
			<p>
				{!status.local.consent
					? "Record camera consent in Setup first."
					: status.armed
						? "Turn off protection to change cameras."
						: saved
							? "Enrollment and protection use the same saved camera. List cameras to check or change it."
							: "With one camera, FaceSentinel remembers it on first use. With several cameras, choose one before starting."}
			</p>
			{missing && (
				<p role="alert">
					Saved camera unavailable. Reconnect it or choose another camera.
				</p>
			)}
			<div className="actions">
				<button
					type="button"
					disabled={blocked}
					onClick={() =>
						run(async () => {
							const options = await listCameras();
							setDevices(options);
							choose(options.find(([id]) => id === saved)?.[0] ?? "");
							return options.length
								? "Camera list refreshed."
								: "No camera found. Check the connection and camera permissions.";
						})
					}
				>
					List cameras
				</button>
				{devices && devices.length > 0 && (
					<>
						<label>
							Camera for enrollment and protection{" "}
							<select
								disabled={blocked}
								value={choice}
								onChange={(e) => choose(e.target.value)}
							>
								<option value="">Choose a camera</option>
								{devices.map(([id, name], i) => (
									<option key={id} value={id}>
										{i + 1}. {name}
										{id === saved ? " (saved)" : ""}
									</option>
								))}
							</select>
						</label>
						<button
							type="button"
							disabled={blocked || !choice || choice === saved}
							onClick={() =>
								run(async () => {
									await execute("select_camera", { id: choice });
									return "Camera saved for enrollment and protection.";
								})
							}
						>
							Verify and save camera
						</button>
					</>
				)}
			</div>
		</section>
	);
}
