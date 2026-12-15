import test from "node:test";
import assert from "node:assert/strict";
import Ajv from "ajv";
import schema from "../../models/manifest.schema.json" with { type: "json" };
import manifest from "../../models/manifest.json" with { type: "json" };

const valid = new Ajv().compile(schema);
test("checked-in manifest pins detection, recognition and liveness metadata", () => {
	assert.ok(valid(manifest));
	assert.deepEqual(
		manifest.models.map((m) => m.id),
		["yunet", "sface-int8", "minifasnet-v2"],
	);
});
test("require digest and tensor metadata", () => {
	const tensor = { name: "test", shape: [1, 3], dtype: "float32" };
	const model = {
		id: "mock",
		version: "1",
		upstreamRevision: "abc",
		sourceUrl: "https://example.invalid/test",
		sha256: "a".repeat(64),
		bytes: 1,
		license: "synthetic",
		inputs: [tensor],
		outputs: [tensor],
		colorOrder: "RGB",
		normalization: "none",
		cropAlignment: "none",
		quantization: "none",
	};
	const check = (changes) =>
		valid({ schemaVersion: 1, models: [{ ...model, ...changes }] });
	assert.ok(check({}));
	for (const change of [
		{ sha256: "bad" },
		{ inputs: [] },
		{ outputs: [{}] },
		{ bytes: 0 },
		{ license: "" },
	])
		assert.equal(check(change), false);
});

test("converted MiniFASNet distinguishes source and deployment artifacts", () => {
	const model = manifest.models.find((item) => item.id === "minifasnet-v2");
	assert.equal(model.conversion, "scripts/convert_minifas.py");
	assert.match(model.sourceSha256, /^[a-f0-9]{64}$/);
	assert.notEqual(model.sourceSha256, model.sha256);
	assert.deepEqual(model.inputs, [
		{ name: "bgr", shape: [1, 3, 80, 80], dtype: "float32" },
	]);
	assert.deepEqual(model.outputs, [
		{ name: "logits", shape: [1, 3], dtype: "float32" },
	]);
});
