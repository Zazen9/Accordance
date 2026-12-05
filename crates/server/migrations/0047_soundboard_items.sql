CREATE TABLE soundboard_items (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    preset TEXT,
    audio_id TEXT UNIQUE,
    pcm BLOB,
    CHECK (
        (preset IS NOT NULL AND audio_id IS NULL AND pcm IS NULL)
        OR (preset IS NULL AND audio_id IS NOT NULL AND pcm IS NOT NULL)
    )
);
--> statement-breakpoint
INSERT INTO soundboard_items (id, name, preset) VALUES
    ('chime', 'Chime', 'chime'),
    ('drumroll', 'Drumroll', 'drumroll'),
    ('fanfare', 'Fanfare', 'fanfare');
--> statement-breakpoint
INSERT OR IGNORE INTO role_permissions (role_id, permission, created_at)
SELECT id, 'MANAGE_SOUNDBOARD', unixepoch() FROM roles WHERE id = 1;
