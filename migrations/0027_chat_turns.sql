-- Chat turns survive disconnects and restarts. A turn is queued when the owner
-- sends, claimed once by the stream that runs it (so a retry or a second tab
-- never runs it twice), and ends done, failed, cancelled or interrupted (the
-- server restarted mid-reply; the owner sees a note and can ask again).
CREATE TABLE chat_turns (
    id               TEXT PRIMARY KEY,
    conversation_id  TEXT NOT NULL,
    user_id          TEXT NOT NULL,
    message_id       TEXT NOT NULL,
    tweak            TEXT,
    status           TEXT NOT NULL CHECK (status IN ('queued', 'running', 'done', 'failed', 'cancelled', 'interrupted')),
    error            TEXT,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE INDEX chat_turns_conversation ON chat_turns (conversation_id, created_at);
