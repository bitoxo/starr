-- How a sound model hears the tracks. Additive (ADR 0008): an older release
-- ignores it.

-- The model a row was measured with, beside the `version` of the analyser and
-- the `file`: when one of the three is another one now, the track is measured
-- again. NULL: before there was a model.
ALTER TABLE track_sound ADD COLUMN model TEXT;
ALTER TABLE track_sound ADD COLUMN model_version INTEGER;

-- One row per track and model, written together with its `track_sound` and
-- gone with the track. A measured track without a row for its model has too
-- little to hear. Vectors of different models or versions cannot be compared.
--
-- Little-endian 16-bit floats (`starr_audio::SoundVector`). About 3.6 KB, so
-- each row has a page to itself.
CREATE TABLE track_vector (
    track_id          INTEGER NOT NULL REFERENCES track (id) ON DELETE CASCADE,
    model             TEXT NOT NULL,
    model_version     INTEGER NOT NULL,
    vector            BLOB NOT NULL,
    tag_logits        BLOB NOT NULL,
    tag_probabilities BLOB NOT NULL,
    pooled            BLOB NOT NULL,
    PRIMARY KEY (track_id, model)
) STRICT;
