ALTER TABLE users ADD COLUMN presence_mode TEXT NOT NULL DEFAULT 'automatic' CHECK (presence_mode IN ('automatic', 'away', 'offline', 'dynamic'));
--> statement-breakpoint
CREATE INDEX users_presence_mode_override ON users (id, presence_mode) WHERE presence_mode <> 'automatic';
