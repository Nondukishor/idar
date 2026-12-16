import { ScanFace, ShieldOff } from "lucide-react";

/** How protection looks at a glance; drives the ring and the status pill. */
export type Tone = "off" | "watching" | "checking" | "rest" | "fault";

const TICKS = 60;

/**
 * The watch ring: the same tick ring the face scan uses, here showing
 * protection. Dim when off, a slow mint sweep while watching, amber while it
 * checks who is there.
 */
export function Emblem({ tone }: { tone: Tone }) {
	const Icon = tone === "off" ? ShieldOff : ScanFace;
	return (
		<div className={`watch tone-${tone}`} aria-hidden="true">
			<svg className="dial" viewBox="0 0 200 200" aria-hidden="true">
				<circle className="orbit" cx="100" cy="100" r="99" />
				{Array.from({ length: TICKS }, (_, i) => {
					const a = (i / TICKS) * Math.PI * 2 - Math.PI / 2;
					const [c, s] = [Math.cos(a), Math.sin(a)];
					return (
						<line
							// biome-ignore lint/suspicious/noArrayIndexKey: fixed ticks
							key={i}
							style={{ animationDelay: `${(i / TICKS) * 4 - 4}s` }}
							x1={100 + c * 78}
							y1={100 + s * 78}
							x2={100 + c * 90}
							y2={100 + s * 90}
						/>
					);
				})}
				<circle className="iris" cx="100" cy="100" r="60" />
			</svg>
			<Icon className="watch-icon" />
		</div>
	);
}
