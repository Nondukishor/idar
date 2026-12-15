import { createRoot } from "react-dom/client";
import "./style.css";

function App() {
	return (
		<main>
			<header>
				<strong>◉　FaceSentinel</strong>
				<small>Development build</small>
			</header>
			<section>
				<svg
					aria-hidden="true"
					width="68"
					height="76"
					viewBox="0 0 68 76"
					fill="none"
					stroke="currentColor"
					strokeWidth="3"
					strokeLinejoin="round"
				>
					<path d="M34 4 63 15v19Q63 57 34 72 5 57 5 34V15Z" />
					<path d="M28 29v14m12-14v14" strokeWidth="5" />
				</svg>
				<h1>Protection is off</h1>
				<p>
					This preview can’t monitor your presence or lock your screen. Use your
					system’s lock shortcut when you step away.
				</p>
			</section>
			<footer>Camera off　·　No models loaded</footer>
		</main>
	);
}
const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
