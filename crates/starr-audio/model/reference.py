"""What the ORIGINAL MusiCNN code and checkpoint say about a few generated
signals: the reference values of the tests, and the weights for export.py.

    TF_USE_LEGACY_KERAS=1 python -I reference.py MUSICNN_REPO WEIGHTS.npz FIXTURES

MUSICNN_REPO is a checkout of github.com/jordipons/musicnn at commit
516acb2a0ff5ef73f64547898e018e793152c506. Needs Python 3.12,
tensorflow==2.17.1, tf_keras==2.17.0 and librosa==0.11.0 (with numpy 1.26.4,
soxr 1.2.0 and scipy 1.17.1).

Writes 32-bit little-endian floats, one signal after the other:
  front.f32  every 11th frame of the original's log-mel patch (17 x 96)
  model.f32  vector (200), logits (50) and pooled layer (1506) for the
             patches of `patch`, which no front end has touched
  whole.f32  the same three for the signals of front.f32
The signals and patches are generated again in ../src/musicnn.rs.
"""

import os
import sys
import tempfile
from pathlib import Path

os.environ["TF_CPP_MIN_LOG_LEVEL"] = "3"
repo, weights, out = map(Path, sys.argv[1:4])
sys.path.append(str(repo))

import numpy as np
import scipy.io.wavfile
import tensorflow as tf
from musicnn import configuration, models
from musicnn.extractor import batch_data

sys.path.append(str(Path(__file__).parent))
from patches import BANDS, FRAMES, TAU, noise, patch

MODEL = "MSD_musicnn"
assert configuration.N_MELS == BANDS


def signals():
    """Three seconds each, 16 kHz."""
    t = np.arange(48000) / 16000
    beat = np.arange(48000) % 8000 / 16000
    chord = sum(np.sin(TAU * hz * t) for hz in (220, 277.18, 329.63))
    return [
        0.15 * chord + 0.5 * np.exp(-beat * 160) * np.sin(TAU * 1000 * beat),
        0.4 * noise(48000) * (0.5 + 0.5 * np.sin(TAU * 2 * t)),
        0.02 * np.sin(TAU * (50 * t + 7800 / 6 * t * t)),
    ]


x = tf.compat.v1.placeholder(tf.float32, [None, FRAMES, BANDS])
# As in musicnn/extractor.py, with the logits instead of their sigmoid.
with tf.name_scope("model"):
    logits, *_, mean_pool, max_pool, vector = models.define_model(x, tf.constant(False), MODEL, 50)
session = tf.compat.v1.Session()
checkpoint = str(repo / "musicnn" / MODEL) + "/"
tf.compat.v1.train.Saver().restore(session, checkpoint)


def original(patches):
    parts = session.run([vector, logits, max_pool, mean_pool], {x: patches})
    return np.concatenate([part.reshape(len(patches), -1) for part in parts], axis=1)


def write(name, values):
    np.asarray(values, "<f4").tofile(out / name)


patches = []
with tempfile.TemporaryDirectory() as folder:
    for signal in signals():
        path = os.path.join(folder, "signal.wav")
        scipy.io.wavfile.write(path, 16000, signal.astype(np.float32))
        patches.append(batch_data(path, FRAMES, FRAMES)[0][0])
write("front.f32", [found[::11] for found in patches])
write("whole.f32", original(np.array(patches)))
write("model.f32", original(np.array([patch(number) for number in range(3)])))

reader = tf.compat.v1.train.NewCheckpointReader(checkpoint)
names = [n for n in reader.get_variable_to_shape_map() if "Adam" not in n and "_power" not in n]
np.savez(weights, **{name: reader.get_tensor(name) for name in names})
