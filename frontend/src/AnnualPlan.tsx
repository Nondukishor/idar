import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type Action = "price" | "access" | "purchase" | "restore" | "terms" | "manage";
const store = (action: Action) => invoke<string>("annual_plan", { action });

export function AnnualPlan({ armed }: { armed: boolean }) {
	const [price, setPrice] = useState<string>();
	const [active, setActive] = useState<boolean>();
	const [busy, setBusy] = useState(false);
	const [message, setMessage] = useState("");
	useEffect(() => {
		if (busy) return;
		let current = true;
		async function refresh() {
			try {
				const access = await store("access");
				if (!current) return;
				setActive(access === "active");
				if (access !== "active") {
					const value = await store("price");
					if (current) setPrice(value);
				}
			} catch {
				if (current) setPrice("");
			}
		}
		refresh();
		window.addEventListener("focus", refresh);
		const timer = window.setInterval(refresh, 60000);
		return () => {
			current = false;
			window.removeEventListener("focus", refresh);
			window.clearInterval(timer);
		};
	}, [busy]);
	async function perform(action: Action) {
		setBusy(true);
		setMessage("");
		try {
			const result = await store(action);
			if (result === "active") setActive(true);
			if (result === "inactive") {
				setActive(false);
				setMessage("No active subscription found for this Apple Account.");
			}
			if (result === "pending")
				setMessage("Purchase pending approval. Check back after approval.");
			if (result === "cancelled") setMessage("Purchase canceled.");
		} catch (e) {
			setMessage(String(e));
		} finally {
			setBusy(false);
		}
	}
	return (
		<section className="card" aria-label="IDAR Annual">
			<h2>IDAR Annual{active ? " · Active" : ""}</h2>
			<p>
				Automatic screen locking in both modes, plus app hiding in Balanced
				mode. Setup and dry run are free.
			</p>
			{active === false && armed && (
				<p>
					Existing protection can continue until stopped. Starting real
					protection again requires an active subscription.
				</p>
			)}
			<p>
				Apple bills your account at confirmation. Renews yearly unless canceled
				at least 24 hours before renewal. Manage or cancel in your Apple
				Account.
			</p>
			<div className="actions">
				{active === false && price && (
					<button
						type="button"
						className="mint"
						disabled={busy}
						onClick={() => perform("purchase")}
					>
						Subscribe · {price} / year
					</button>
				)}
				{!active && price === "" && (
					<p>App Store pricing is unavailable. Try again later.</p>
				)}
				<button
					type="button"
					disabled={busy}
					onClick={() => perform("restore")}
				>
					Restore purchases
				</button>
				<button type="button" disabled={busy} onClick={() => perform("manage")}>
					Manage subscription
				</button>
			</div>
			{message && <p role="status">{message}</p>}
			<div className="actions">
				<a href="./privacy.html">Privacy policy</a>
				<button type="button" disabled={busy} onClick={() => perform("terms")}>
					Terms of use
				</button>
			</div>
		</section>
	);
}
