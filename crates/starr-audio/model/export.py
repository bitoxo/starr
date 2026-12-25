"""Writes msd_musicnn.onnx from the weights reference.py read from the
original checkpoint, and checks it against the original's values.

    python -I export.py WEIGHTS.npz FIXTURES msd_musicnn.onnx

Needs Python 3.12, torch==2.8.0, onnx==1.17.0, onnxruntime==1.22.1,
numpy==1.26.4 and protobuf==3.20.2: other versions may write other bytes.

Input `mel`: one patch, 1 x 187 frames x 96 bands. Outputs: `vector` (200),
`logits` (50 tags, in the order of MSD_LABELS in musicnn/configuration.py)
and `pooled` (1506: per channel the maximum over time, then the mean).
"""

import hashlib
import sys
from pathlib import Path

import numpy as np
import onnx
import onnxruntime
import torch
from torch import nn

sys.path.append(str(Path(__file__).parent))
from patches import BANDS, FRAMES, patch

weights_file, fixtures, target = map(Path, sys.argv[1:4])
weights = np.load(weights_file)


def layer(kind, number, *names):
    """The weights of the original's `number`th layer of a kind."""
    prefix = kind + (f"_{number}" if number else "")
    return [torch.from_numpy(weights[f"{prefix}/{name}"].astype(np.float32)) for name in names]


def norm(number):
    names = "gamma", "beta", "moving_mean", "moving_variance"
    gamma, beta, mean, variance = layer("batch_normalization", number, *names)
    norm = (nn.BatchNorm2d if number < 9 else nn.BatchNorm1d)(len(gamma), eps=1e-3)
    norm.weight.data, norm.bias.data, norm.running_mean, norm.running_var = gamma, beta, mean, variance
    return norm


def conv(number):
    kernel, bias = layer("conv2d", number, "kernel", "bias")
    kernel = kernel.permute(3, 2, 0, 1).contiguous()
    conv = nn.Conv2d(kernel.shape[1], kernel.shape[0], kernel.shape[2:])
    conv.weight.data, conv.bias.data = kernel, bias
    return conv


def dense(number):
    kernel, bias = layer("dense", number, "kernel", "bias")
    kernel = kernel.T.contiguous()
    dense = nn.Linear(kernel.shape[1], kernel.shape[0])
    dense.weight.data, dense.bias.data = kernel, bias
    return dense


class MusiCNN(nn.Module):
    def __init__(self):
        super().__init__()
        self.norms = nn.ModuleList(norm(i) for i in range(11))
        self.convs = nn.ModuleList(conv(i) for i in range(8))
        self.denses = nn.ModuleList(dense(i) for i in range(2))

    def block(self, i, x, before, after):
        """Convolution, padded in time only."""
        x = nn.functional.pad(x, (0, 0, before, after))
        return self.norms[i + 1](torch.relu(self.convs[i](x)))

    def middle(self, i, x):
        return self.block(i, x.transpose(1, 2)[:, None], 3, 3)[..., 0]

    def forward(self, mel):
        x = self.norms[0](mel[:, None])
        timbre = [self.block(i, x, 3, 3).amax(3) for i in (0, 1)]
        # TensorFlow's padding "same" for even sizes.
        rhythm = [self.block(i, x, k // 2 - 1, k // 2).amax(3) for i, k in ((2, 128), (3, 64), (4, 32))]
        front = torch.cat(timbre + rhythm, 1)
        a = self.middle(5, front)
        b = self.middle(6, a) + a
        c = self.middle(7, b) + b
        x = torch.cat([front, a, b, c], 1)
        highest, mean = x.amax(2), x.mean(2)
        x = self.norms[9](torch.stack([highest, mean], 2).flatten(1))
        vector = self.norms[10](torch.relu(self.denses[0](x)))
        return vector, self.denses[1](vector), torch.cat([highest, mean], 1)


NAMES = ["vector", "logits", "pooled"]
torch.onnx.export(
    MusiCNN().eval(),
    torch.zeros(1, FRAMES, BANDS),
    str(target),
    input_names=["mel"],
    output_names=NAMES,
    opset_version=17,
    dynamo=False,
)
onnx.checker.check_model(onnx.load(str(target)))

session = onnxruntime.InferenceSession(str(target), providers=["CPUExecutionProvider"])
expected = np.fromfile(fixtures / "model.f32", "<f4").reshape(3, -1)
for number, want in enumerate(expected):
    mel = patch(number).astype(np.float32)[None]
    got = np.concatenate([part[0] for part in session.run(NAMES, {"mel": mel})])
    furthest = [np.abs(got - want)[part].max() for part in np.split(np.arange(1756), [200, 250])]
    print(f"patch {number}: furthest from the original", dict(zip(NAMES, furthest)))
    assert max(furthest) < 1e-3
print(target.stat().st_size, "bytes, SHA-256", hashlib.sha256(target.read_bytes()).hexdigest())
