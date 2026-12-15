#!/usr/bin/env python3
"""Convert a GigaEdge Enhance 48 kHz ONNX model to the safetensors file the crate loads.

    python -I tools/convert.py model.onnx weights/quality48.safetensors

Needs `onnx` and `numpy`. GRU weights are anonymous constants in the graph, so they
are found by walking back from each GRU node; they keep PyTorch's gate order (r, z, n).
"""
import json
import struct
import sys

import numpy as np
import onnx
from onnx import numpy_helper

src, dst = sys.argv[1:3]
graph = onnx.load(src).graph
producer = {o: n for n in graph.node for o in n.output}
tensors = {}

for init in graph.initializer:
    name = init.name.removeprefix("discriminative.")
    if name.startswith("generative."):
        name = "stage2." + name.removeprefix("generative.")
    if "." in name:
        tensors[name] = numpy_helper.to_array(init)


def big_constants(name):
    """The distinct constants of 100+ elements feeding `name`, in graph order."""
    node = producer.get(name)
    if node is None:
        return []
    if node.op_type == "Constant":
        value = node.attribute[0]
        array = numpy_helper.to_array(value.t) if value.HasField("t") else None
        return [(name, array)] if array is not None and array.size >= 100 else []
    found = []
    for i in node.input:
        for item in big_constants(i):
            if item[0] not in [f[0] for f in found]:
                found.append(item)
    return found


grus = [n for n in graph.node if n.op_type == "GRU"]
names = ["gru1", "gru2", "stage2.gru1", "stage2.gru2"]
assert len(grus) in (2, 4), f"unexpected number of GRUs: {len(grus)}"
for node, name in zip(grus, names):
    attrs = {a.name: a.i for a in node.attribute}
    assert attrs.get("linear_before_reset") == 1
    (w,), (r,), bias = (big_constants(node.input[i]) for i in (1, 2, 3))
    assert len(bias) == 2
    tensors |= {f"{name}.w": w[1], f"{name}.r": r[1],
                f"{name}.wb": bias[0][1], f"{name}.rb": bias[1][1]}

header = {"__metadata__": {
    "source": "ai-sage/GigaEdge-Enhance",
    "license": "MIT, Copyright (c) 2026 Giga",
}}
blob = b""
for name in sorted(tensors):
    array = np.ascontiguousarray(tensors[name], dtype="<f4")
    assert np.isfinite(array).all(), name
    data = array.tobytes()
    header[name] = {"dtype": "F32", "shape": list(array.shape),
                    "data_offsets": [len(blob), len(blob) + len(data)]}
    blob += data
head = json.dumps(header, separators=(",", ":")).encode()
head += b" " * (-len(head) % 8)
with open(dst, "wb") as f:
    f.write(struct.pack("<Q", len(head)) + head + blob)
print(f"{dst}: {len(tensors)} tensors, {len(blob) / 4:,.0f} parameters")
