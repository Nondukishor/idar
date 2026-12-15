export function Emblem() {
	return (
		<svg className="emblem" viewBox="0 0 340 260" aria-hidden="true">
			<defs>
				<radialGradient id="glow">
					<stop stopColor="#32dfbb" stopOpacity=".29" />
					<stop offset="1" stopColor="#39dfd7" stopOpacity="0" />
				</radialGradient>
				<linearGradient id="glass" x1="0" y1="0" x2="1" y2="1">
					<stop stopColor="#59d6bf" />
					<stop offset=".52" stopColor="#217b78" />
					<stop offset="1" stopColor="#0c394a" />
				</linearGradient>
				<linearGradient id="rim" x1="0" y1="0" x2=".7" y2="1">
					<stop stopColor="#c6fff1" />
					<stop offset="1" stopColor="#39ccb2" />
				</linearGradient>
				<path
					id="crest"
					d="M170 47 Q204 68 236 73 V124 Q236 183 170 214 Q104 183 104 124 V73 Q136 68 170 47Z"
				/>
			</defs>
			<circle cx="170" cy="130" r="165" fill="url(#glow)" />
			{[96, 119, 144, 175].map((r) => (
				<circle
					key={r}
					cx="170"
					cy="130"
					r={r}
					stroke="#78e8d0"
					strokeOpacity=".2"
					fill="none"
				/>
			))}
			<circle
				cx="170"
				cy="130"
				r="108"
				stroke="#85f4d9"
				opacity=".6"
				strokeDasharray="1 6"
				strokeWidth="3"
				fill="none"
			/>
			<g fill="#77edd1">
				<circle cx="51" cy="130" r="3" />
				<circle cx="263" cy="56" r="3" />
				<circle cx="270" cy="234" r="2" />
				<circle cx="85" cy="44" r="2" />
			</g>
			<use href="#crest" y="6" fill="#105963" stroke="#3eb8a9" />
			<use
				href="#crest"
				fill="url(#glass)"
				stroke="url(#rim)"
				strokeWidth="2"
			/>
			<path
				fill="#051f35"
				opacity=".16"
				d="M170 48Q204 69 235 74V124Q235 183 170 213Z"
			/>
			<use
				href="#crest"
				transform="translate(17 13) scale(.9)"
				stroke="#b0fff0"
				strokeOpacity=".53"
				fill="none"
			/>
			<g fill="#d8fff4">
				<rect x="149" y="102" width="14" height="49" rx="5" />
				<rect x="177" y="102" width="14" height="49" rx="5" />
			</g>
		</svg>
	);
}
