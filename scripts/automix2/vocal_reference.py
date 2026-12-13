"""Rebuild a vocal network's reference logits from its ONNX file (plan C3).

The Rust test pins rten to PyTorch on a fixed input (`vocal_reference.json`).
train_vocal.py writes that reference itself; this rebuilds it from an exported
network alone: the ONNX export folds each batch norm into its convolution, so
the folded weights go back into `VocalNet` with its batch norms set to the
identity and run in eval mode, and ONNX's own reference implementation
(`onnx.reference`) must agree. Used for the first trained network, whose
training run computed its reference in training mode.

  scripts/automix2/.venv/Scripts/python.exe -I scripts/automix2/vocal_reference.py \
      lab-out/vocal/model/vocal.onnx crates/oxitide-audio/src/automix2/vocal_reference.json
"""

import json
import os
import sys

import numpy as np
import onnx
import torch
import torch.nn as nn
from onnx import numpy_helper
from onnx.reference import ReferenceEvaluator

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from train_vocal import MEL, VocalNet  # noqa: E402


def reference_input():
    """The fixed input of train_vocal.py's reference: [MEL, 120]."""
    k = np.arange(MEL)[:, None]
    f = np.arange(120)[None, :]
    return (np.sin(0.37 * k + 0.11 * f) * np.cos(0.05 * f) * 1.5).astype(np.float32)


def main():
    onnx_path, out_path = sys.argv[1], sys.argv[2]
    graph = onnx.load(onnx_path)
    inits = {i.name: numpy_helper.to_array(i) for i in graph.graph.initializer}
    convs = [n for n in graph.graph.node if n.op_type == "Conv"]
    if any(n.op_type == "BatchNormalization" for n in graph.graph.node):
        sys.exit("the graph still has batch norms: load them instead of folding")

    net = VocalNet()
    net.eval()
    layers = [m for m in net.modules() if isinstance(m, (nn.Conv1d, nn.Conv2d))]
    if len(layers) != len(convs):
        sys.exit(f"{len(convs)} convolutions in the graph, {len(layers)} in VocalNet")
    with torch.no_grad():
        for layer, node in zip(layers, convs):
            w, b = inits[node.input[1]], inits[node.input[2]]
            if tuple(layer.weight.shape) != w.shape:
                sys.exit(f"{node.name}: {w.shape} vs {tuple(layer.weight.shape)}")
            layer.weight.copy_(torch.from_numpy(w.copy()))
            layer.bias.copy_(torch.from_numpy(b.copy()))
        for bn in (m for m in net.modules() if isinstance(m, (nn.BatchNorm1d, nn.BatchNorm2d))):
            bn.weight.fill_(1.0)
            bn.bias.zero_()
            bn.running_mean.zero_()
            bn.running_var.fill_(1.0 - bn.eps)

    x = reference_input()
    with torch.no_grad():
        ours = net(torch.from_numpy(x)[None, None])[0].numpy()
    theirs = ReferenceEvaluator(graph).run(None, {"mel": x[None, None]})[0][0]
    diff = float(np.abs(ours - theirs).max())
    print(f"PyTorch (eval, folded weights) vs onnx.reference: max |diff| {diff:.2e}")
    if diff > 1e-3:
        sys.exit("they disagree: not writing a reference")
    with open(out_path, "w") as fh:
        json.dump({"frames": int(x.shape[1]), "logits": [round(float(v), 6) for v in ours]}, fh)
    print(f"wrote {out_path}")


if __name__ == "__main__":
    main()
