"""Offline export and synthetic reference generation. See docs/phase5.md."""
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import sys

import numpy as np
import onnx
import torch

DIGESTS = {
    "MiniFASNet.py": "e498c4ec5e1ddfaba62b941a126c19d65aa564999f3309661fe43ee8bf38acd7",
    "generate_patches.py": "cd33552d5ca920088143daafceba3c19b7a64bf9aac125241803e1b4af698d65",
    "weights.pth": "a5eb02e1843f19b5386b953cc4c9f011c3f985d0ee2bb9819eea9a142099bec0",
}


def source(directory, name):
    data = (directory / name).read_bytes()
    if sha256(data).hexdigest() != DIGESTS[name]:
        raise ValueError(f"Unexpected upstream file: {name}")
    return data


def upstream(directory, name):
    namespace = {"__name__": "pinned_upstream"}
    exec(compile(source(directory, name), name, "exec"), namespace)
    return namespace


def export(net):
    stream = BytesIO()
    torch.onnx.export(
        net, torch.zeros(1, 3, 80, 80), stream, input_names=["bgr"],
        output_names=["logits"], opset_version=17, dynamo=False,
        do_constant_folding=False,
    )
    model = onnx.load_model_from_string(stream.getvalue())
    onnx.checker.check_model(model, full_check=True)
    for tensor in [*model.graph.input, *model.graph.output]:
        print(tensor.name, onnx.helper.printable_type(tensor.type))
    return stream.getvalue()


def references(net, cropper, out):
    y, x = np.indices((173, 217))
    bgr = np.stack([x + y, 3*x + 7*y, (x ^ y)*5], axis=-1).astype(np.uint8)
    bgr.tofile(out / "synthetic.bgr")
    cases = []
    for i, bbox in enumerate([[79, 60, 47, 53], [0, 1, 34, 47],
                              [170, 129, 46, 43], [26, 10, 158, 152]]):
        crop = cropper.crop(bgr, bbox, 2.7, 80, 80)
        crop.tofile(out / f"crop-{i}.bgr")
        tensor = torch.from_numpy(crop.transpose(2, 0, 1)).float().unsqueeze(0)
        probs = torch.softmax(net(tensor), dim=1)[0]
        cases.append({"bounds": bbox, "probabilities": probs.tolist()})
    (out / "reference.json").write_text(json.dumps(cases))


@torch.no_grad()
def main(directory, out):
    torch.set_num_threads(1)
    torch.manual_seed(0)
    network = upstream(directory, "MiniFASNet.py")["MiniFASNetV2"](conv6_kernel=(5, 5))
    cropper = upstream(directory, "generate_patches.py")["CropImage"]()
    state = torch.load(BytesIO(source(directory, "weights.pth")),
                       map_location="cpu", weights_only=True)
    network.load_state_dict({k.removeprefix("module."): v for k, v in state.items()}, strict=True)
    network.eval()
    data = export(network)
    manifest = Path(__file__).resolve().parents[1] / "models/manifest.json"
    meta = next(m for m in json.loads(manifest.read_text())["models"]
                if m["id"] == "minifasnet-v2")
    if (len(data) != meta["bytes"] or sha256(data).hexdigest() != meta["sha256"]
            or DIGESTS["weights.pth"] != meta["sourceSha256"]):
        raise ValueError("Converted model differs from the pinned manifest")
    print(len(data), sha256(data).hexdigest())
    out.mkdir(parents=True, exist_ok=False)
    (out / "minifas.onnx").write_bytes(data)
    references(network, cropper, out)


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
