"""Generated input, the same in reference.py, export.py and ../src/musicnn.rs."""

import numpy as np

FRAMES, BANDS, TAU = 187, 96, 2 * np.pi


def noise(count):
    """Lehmer's generator, -1 to 1."""
    state, values = 1, np.empty(count)
    for i in range(count):
        state = state * 48271 % 2147483647
        values[i] = state / 2147483647 * 2 - 1
    return values


def patch(number):
    """In the range of a real one, 0 to 5, and different for each number."""
    frame, band = np.mgrid[0:FRAMES, 0:BANDS]
    wave = np.sin(TAU * frame / (12 + 9 * number)) * np.cos(TAU * band / (17 + 16 * number))
    fall = 3 - 2 * band / BANDS
    return np.maximum(fall + wave + 0.6 * noise(FRAMES * BANDS).reshape(FRAMES, BANDS), 0)
