# 4 · Chat, files and event consistency

[Atlas](README.md) · [Server](03-server.md) · [Next — calls](05-calls.md) · [Procedures](routes.md)

## Open a channel

[ServerView](../crates/app/src/server.rs) owns the selected conversation and member directory. [Chat](../crates/app/src/chat.rs#L33) has a local draft, staged attachment, edit and deletion state, and an ordered map keyed by `(created_at, id)`. Member IDs identify authors. Display names can change.

1. Install `messages.onNew` and await `started` before fetching the first page. This closes the gap between the initial page request and new-message delivery. If subscription fails, still load history and show the live error.
2. [messages.get](../crates/server/src/trpc/procedures.rs#L85) checks the request, channel access and paging limits. [page](../crates/server/src/messages.rs#L450) orders newest first by creation time then ID. Cursor comparisons must include both when timestamps tie. A normal page is capped at 100. Targeted jumps have a separate context limit.
3. [join_relations](../crates/server/src/messages.rs#L272) enriches messages with files, reactions, reply information and thread summaries. [insert_message](../crates/app/src/chat.rs#L1034) merges duplicates and drops the earliest key above 500. Live root messages are filtered by channel and absence of a parent.
4. Independent streams replace loaded rows, remove deleted IDs and remove messages for a wiped user. They have no shared ordering with a history fetch. An update arriving before its row exists can be ignored, and a stale page can overwrite newer data. Test with deliberately reordered replies before introducing optimistic state.

## Send a message with a file

```mermaid
sequenceDiagram
  actor U as Member
  participant C as Chat
  participant F as HTTP and files
  participant T as messages.send
  participant D as SQLite
  participant B as Publishers
  U->>C: Submit draft
  C->>C: Escape text and encode mentions
  opt One staged attachment
    C->>F: POST /upload with bytes
    F-->>C: Temporary ID
  end
  C->>T: Channel, message markup and temporary file IDs
  T->>T: Validate permissions, settings and content
  opt Files
    T->>F: Save each owned temporary upload
    F->>D: Commit quota and file row
  end
  T->>D: Commit message and message_files
  T->>B: Enrich and publish to allowed users
  B-->>C: messages.onNew
  T-->>C: Message ID
  opt Preview succeeds
    T->>D: Background conditional metadata update
    D-->>B: Re-read and publish update
    B-->>C: messages.onUpdate
  end
```

The diagram shows logical causality. A subscription and the mutation response can arrive in either order. The composer relies on the live row for display. Check history before retrying a timed-out send. Some work after the message commit can still return an error.

### Contract details

- [Composer](../crates/app/src/chat.rs#L194) trims input, prevents duplicate submission while sending or pasting, accepts an attachment-only message and uses [mentions.rs](../crates/app/src/mentions.rs) to encode recognized names into escaped message markup. DMs skip channel mention lookup. Preserve target IDs across edits. A displayed string is not a stable identity.
- [send_message](../crates/server/src/trpc/procedures.rs#L152) checks 10,000 characters, a hard 20-file ceiling plus the configured limit, server and channel SEND_MESSAGES, same-channel parent and reply targets, DM and upload settings and UPLOAD_FILES when needed. It checks emptiness before and after [HTML sanitization](../crates/server/src/sanitize.rs). Client escaping alone is insufficient.
- Temporary file saves happen **before** the transaction inserting `messages` and `message_files`. Reply follow state, publishing, reply counts and preview work follow commit. A failure after file promotion can leave unreferenced rows. A failure after message commit can leave a visible row despite a client error.
- [publish_message](../crates/server/src/publishers.rs#L11) re-reads the enriched row and targets online members with visibility. Root messages also reach the read-delta branch. At this revision `create` chooses the topic, while the delta branch tests whether this is a reply. Check update behavior before introducing a new delta consumer.

## Unread, notifications and DMs

[Global new-message handling](../crates/app/src/server.rs#L604) maintains counts and alerts independently of a mounted Chat view. It merges DM conversation updates with new messages and remembers pending timestamps when the first message wins the race. [use_unread_counts](../crates/app/src/notifications.rs#L237) starts from join counts, subscribes to absolute updates and coalesces `channels.markAsRead` while the active conversation is focused and the stream ready. The client does not need to add the server's delta a second time. Notification eligibility also depends on scope, mutes, cooldown, recipient and platform permission.

[Opening and closing DMs](../crates/server/src/trpc/procedures.rs#L325) uses a channel with a participant pair and individual close timestamps. Reopening an existing conversation differs from creating its channel and permissions. Closing a conversation hides it for a participant. Account purge has separate deletion semantics. Test participant isolation for messages, attachments, subscriptions, search and notifications.

## Edits, reactions, pins, threads and search

| Operation | Interaction and edge case |
|---|---|
| Edit/delete | [Procedures](../crates/server/src/trpc/procedures.rs#L939) check the actor and target, then republish or send a targeted deletion. Editing can invalidate previews and mentions. A late preview must not restore an old edit. |
| Reaction | [toggle_reaction](../crates/server/src/trpc/procedures.rs#L1096) and [0048](../crates/server/migrations/0048_one_reaction_per_member.sql) enforce a single member reaction per message. A 32-way striped lock orders writes and broadcasts. Handle a changed choice separately from toggling off. [Custom emoji](../crates/server/src/trpc/emojis.rs) can reference files. |
| Pins | [Browse](../crates/app/src/chat/browse.rs) shows a snapshot. Chat re-fetches before a toggle to reduce accidental reversals. The server operation is still a toggle, so concurrent writers can race. |
| Thread | `parentMessageId` denotes a one-level thread. `replyToMessageId` is a reference to another message. [threads.rs](../crates/server/src/threads.rs) maintains follows, parent author and mention enrollment, read markers and counts. The standard client timeline filters out thread replies. Server thread procedures extend beyond the current client wrappers. |
| Search | [Validation](../crates/server/src/trpc/procedures.rs#L28) checks normalized length of 2–24 UTF-16 units and server enablement. [Search](../crates/server/src/messages.rs#L65) restricts to visible non-DM channels, runs message and filename GLOB queries, checks plain text for up to 100 message candidates, and returns up to 25 of each result kind with a truncation flag. The keyed results panel fetches context without replacing the draft. |

## File lifecycle and authorization

```mermaid
flowchart LR
  Upload[Receiving in uploads] -->|size matches| Temp[Temp ID in memory and tmp bytes]
  Temp -->|60 s expiry or discard| Remove[Remove temp bytes]
  Temp -->|save and reserve name| Disk[Storage public bytes]
  Disk -->|quota transaction| Row[files row]
  Row -->|attach| Ref[Live reference]
  Ref -->|read| Verify[Reference and access checks]
  Verify -->|allowed| Deliver[Stream or thumbnail]
  Ref -->|detach| Cleanup[Retire or orphan cleanup]
  Row -->|no reference after grace| Cleanup
  Cleanup --> Unlink[Delete bytes or retry queued work]
```

**Upload.** [Client HTTP](../crates/accordance-api/src/http.rs) sends binary content with `x-file-name` and `x-token`. [Server intake](../crates/server/src/files.rs#L214) checks length, purpose, user, settings and size, normalizes names and streams to disk with hashing. It checks actual length. A temporary ID belongs to its uploader. The UI currently stages one file, although the server accepts an array.

**Commit.** [save_file](../crates/server/src/files.rs#L469) applies purpose-specific rules, reserves a unique name on disk, moves bytes, takes the temporary entry, then runs `BEGIN IMMEDIATE` for quota accounting and file insertion. Role/user and server quotas can trigger eviction according to policy. There is best-effort removal on failed insert. A process crash between disk and SQL still needs separate recovery. [jobs.rs](../crates/server/src/jobs.rs) scans up to 500 unreferenced rows older than 15 minutes on startup and on quarter hours and handles queued deletions. A row scan cannot find bytes with no row.

**Retrieve.** [serve_public](../crates/server/src/files.rs#L795) resolves a stored basename, rejects orphaned records, distinguishes attachments from assets and checks current access to a referencing channel for attachments. [Attachment authorization](../crates/server/src/http/attachment_session.rs) supports bearer access and a one-hour HttpOnly, SameSite=Lax cookie scoped to `/public/` with Secure determined by transport. A browser form can establish access. Certain assets require expiring signed URLs when configured, with a logo exception. A URL alone does not establish attachment access. Check [thumbnail limits and cache](../crates/server/src/thumbnails.rs) after access checks. Thumbnails are separate from recompressing stored originals.

**External previews.** [media_preview.rs](../crates/server/src/media_preview.rs) limits concurrent enrichment to four jobs and proxying to 32 permits. It restricts schemes, credentials and addresses, validates each redirect and pins a checked resolution for the request. The preview worker conditionally updates metadata and republishes through the normal message audience. Keep the signed proxy distinct from the local file handler. For diagnostics record status, stage and sizes without URLs, file names, credentials or private content.
