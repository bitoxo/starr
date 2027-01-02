-- sorter_answer: an admin's answer about the files the sorter asks about,
-- which does not count before due_at, so that it can be undone. One for an
-- album. batch: those given at once, undone at once. kind: take (the files
-- are edition), again (they go back to the service that brought them),
-- keep_old (the old files stay instead). It is for question, NULL if the
-- sorter had none, about delivery: once either is another one, the answer
-- says nothing any more.
CREATE TABLE sorter_answer (
    acquisition_id INTEGER PRIMARY KEY REFERENCES acquisition (id) ON DELETE CASCADE,
    batch          TEXT NOT NULL,
    kind           TEXT NOT NULL CHECK (kind IN ('take', 'again', 'keep_old')),
    question       TEXT,
    delivery       INTEGER NOT NULL,
    edition        TEXT,
    by_name        TEXT NOT NULL,
    due_at         TEXT NOT NULL
) STRICT;
