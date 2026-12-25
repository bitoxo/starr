# The sound model

`msd_musicnn.onnx` is MusiCNN, trained on the Million Song Dataset to tag music, by Jordi Pons, Music Technology Group, Universitat Pompeu Fabra: <https://github.com/jordipons/musicnn>. Its weights are unchanged; only the file format is ours. It ships inside the Starr binary under the [ISC licence](LICENSE.md) of that repository.

| | |
|---|---|
| Source | the checkpoint `musicnn/MSD_musicnn` at commit `516acb2a0ff5ef73f64547898e018e793152c506` |
| Size | 3,188,884 bytes |
| SHA-256 | `2cedc0a4b0b7ea99336271cfd1139ffadc71122a11fc6960b9ead0839adff734` |
| Input | 187 frames × 96 mel bands: three seconds at 16 kHz |
| Outputs | `vector` (200), `logits` (50 tags), `pooled` (1506: the maximum, then the mean of 753 channels over time) |

## How the file and the reference values were made

Two environments, for TensorFlow and PyTorch exclude each other; the versions are at the top of each script.

```sh
git clone https://github.com/jordipons/musicnn && git -C musicnn checkout 516acb2a0ff5ef73f64547898e018e793152c506
TF_USE_LEGACY_KERAS=1 python -I reference.py musicnn weights.npz ../tests/fixtures/musicnn
python -I export.py weights.npz ../tests/fixtures/musicnn msd_musicnn.onnx
```

`reference.py` runs the original code on generated signals and keeps what it answers; the tests in `../src/musicnn.rs` hold Starr's own front end and the exported network to that. `export.py` rebuilds the network from the weights, writes the file and compares it with the same values. No recordings are involved.

Another file, or another way to choose what the model hears, needs a new `MODEL` or `MODEL_VERSION` in `../src/lib.rs`: Starr then measures every track again.
