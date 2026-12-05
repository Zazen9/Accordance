-- Keep the latest reaction from each member. Plugin reactions have no user ID.
DELETE FROM message_reactions
WHERE rowid IN (
    SELECT reaction_row FROM (
        SELECT rowid AS reaction_row,
               row_number() OVER (
                   PARTITION BY message_id, user_id ORDER BY created_at DESC, rowid DESC
               ) AS rank
        FROM message_reactions
        WHERE user_id IS NOT NULL
    )
    WHERE rank > 1
);
--> statement-breakpoint
CREATE UNIQUE INDEX reaction_message_user_unique_idx ON message_reactions (message_id, user_id);
