-- The first schema: design.md §11. Timestamps are milliseconds since the Unix epoch.
-- Note paths are relative to the notes folder and use '/' as separator.

CREATE TABLE subjects (
    id          INTEGER PRIMARY KEY,
    name        TEXT    NOT NULL UNIQUE,
    goal        TEXT    NOT NULL DEFAULT '',
    note_path   TEXT    NOT NULL UNIQUE,
    created_at  INTEGER NOT NULL
);

CREATE TABLE areas (
    id            INTEGER PRIMARY KEY,
    subject_id    INTEGER NOT NULL REFERENCES subjects(id) ON DELETE CASCADE,
    name          TEXT    NOT NULL,
    target_level  INTEGER NOT NULL DEFAULT 4 CHECK (target_level BETWEEN 0 AND 5),
    position      INTEGER NOT NULL,
    note_path     TEXT    NOT NULL UNIQUE,
    created_at    INTEGER NOT NULL,
    UNIQUE (subject_id, name)
);

-- Concept names are unique within a subject, which is checked by the app since a
-- concept only knows its area. The constraint below is a backstop within an area.
CREATE TABLE concepts (
    id          INTEGER PRIMARY KEY,
    area_id     INTEGER NOT NULL REFERENCES areas(id) ON DELETE CASCADE,
    name        TEXT    NOT NULL,
    scope       TEXT    NOT NULL DEFAULT '',
    level       INTEGER NOT NULL DEFAULT 0 CHECK (level BETWEEN 0 AND 5),
    fsrs_state  TEXT,     -- JSON; NULL until the concept is first rated
    due_at      INTEGER,  -- NULL while not scheduled
    position    INTEGER NOT NULL,
    note_path   TEXT    NOT NULL UNIQUE,
    created_at  INTEGER NOT NULL,
    UNIQUE (area_id, name)
);
CREATE INDEX concepts_by_area ON concepts (area_id, position);
CREATE INDEX concepts_due ON concepts (due_at) WHERE due_at IS NOT NULL;

-- The parent is a prerequisite of the child. Cycles are refused by the app.
CREATE TABLE concept_edges (
    parent_id  INTEGER NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    child_id   INTEGER NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    PRIMARY KEY (parent_id, child_id),
    CHECK (parent_id <> child_id)
);
CREATE INDEX concept_edges_by_child ON concept_edges (child_id);

CREATE TABLE sessions (
    id              INTEGER PRIMARY KEY,
    subject_id      INTEGER NOT NULL REFERENCES subjects(id) ON DELETE CASCADE,
    kind            TEXT    NOT NULL CHECK (kind IN ('placement', 'deep_dive', 'check')),
    status          TEXT    NOT NULL CHECK (status IN ('active', 'ended')),
    sdk_session_id  TEXT,
    started_at      INTEGER NOT NULL,
    ended_at        INTEGER,
    note_path       TEXT    UNIQUE  -- NULL until the session note is written
);

CREATE TABLE session_focus (
    session_id  INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    concept_id  INTEGER NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,  -- the order the focus was given in
    PRIMARY KEY (session_id, concept_id)
);
CREATE INDEX session_focus_by_concept ON session_focus (concept_id);

-- The full transcript of each session.
CREATE TABLE messages (
    id          INTEGER PRIMARY KEY,
    session_id  INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    role        TEXT    NOT NULL CHECK (role IN ('user', 'assistant')),
    content     TEXT    NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX messages_by_session ON messages (session_id, id);

-- session_id is NULL for a change the learner made by hand.
CREATE TABLE level_changes (
    id          INTEGER PRIMARY KEY,
    concept_id  INTEGER NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    session_id  INTEGER REFERENCES sessions(id) ON DELETE SET NULL,
    from_level  INTEGER NOT NULL CHECK (from_level BETWEEN 0 AND 5),
    to_level    INTEGER NOT NULL CHECK (to_level BETWEEN 0 AND 5),
    reason      TEXT    NOT NULL CHECK (reason <> ''),
    created_at  INTEGER NOT NULL
);
CREATE INDEX level_changes_by_concept ON level_changes (concept_id, id);

-- Kept in full so FSRS parameters can be fitted to the learner later.
CREATE TABLE reviews (
    id                INTEGER PRIMARY KEY,
    concept_id        INTEGER NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    session_id        INTEGER REFERENCES sessions(id) ON DELETE SET NULL,
    proposed_rating   TEXT    NOT NULL CHECK (proposed_rating IN ('again', 'hard', 'good', 'easy')),
    rating            TEXT    NOT NULL CHECK (rating IN ('again', 'hard', 'good', 'easy')),
    reason            TEXT    NOT NULL DEFAULT '',
    stability_before  REAL,
    stability_after   REAL    NOT NULL,
    created_at        INTEGER NOT NULL
);
CREATE INDEX reviews_by_concept ON reviews (concept_id, id);

-- What Claude changed in the notes during a session, for the session summary.
CREATE TABLE note_edits (
    id          INTEGER PRIMARY KEY,
    session_id  INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    note_path   TEXT    NOT NULL,
    diff        TEXT    NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX note_edits_by_session ON note_edits (session_id, id);
