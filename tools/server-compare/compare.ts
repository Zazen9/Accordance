// signs the same test account into two servers that share a copy of one database (the
// reference TypeScript server and the Rust server), runs the same scenario on both and
// diffs every answer.
// usage: bun tools/server-compare/compare.ts <reference url> <rust url> [join|chat|threads]
// - join: handshake, joinServer, renewToken (read only)
// - chat: also message history, an upload, sending a message with it, history again,
//   opening a DM and a few rejected requests (writes: use a fresh copy each run)
// - threads: a thread with a mention, edits, reactions, pins, typing, read markers and
//   deletes, and every event the account received meanwhile (writes, as chat)
// values that legitimately differ per call (handshake hashes, versions, tokens, signed
// link expiries, presence, timestamps of rows written during the run, temporary file
// ids and paths) are normalized before comparing

const [referenceUrl, rustUrl, scenario = 'join'] = process.argv.slice(2);

if (!referenceUrl || !rustUrl) {
  console.error('usage: compare.ts <reference url> <rust url> [join|chat]');
  process.exit(2);
}

const envText = await Bun.file(
  new URL('../dev-server.env.example', import.meta.url)
).text();
const env = Object.fromEntries(
  envText
    .split('\n')
    .filter((line) => line.includes('=') && !line.startsWith('#'))
    .map((line) => line.split('=').map((part) => part.trim()) as [string, string])
);
const identity = process.env.COMPARE_IDENTITY ?? env.ACCORDANCE_TEST_IDENTITY_1;
const password = process.env.COMPARE_PASSWORD ?? env.ACCORDANCE_TEST_PASSWORD_1;

type TCall = (method: string, path: string, input?: unknown) => Promise<any>;

const connect = async (base: string) => {
  const response = await fetch(`${base}/login`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ identity, password })
  });
  const { token } = (await response.json()) as { token: string };
  const ws = new WebSocket(`${base.replace(/^http/, 'ws')}/?connectionParams=1`);
  let nextId = 1;
  const pending = new Map<number, (value: unknown) => void>();

  const events: Record<string, unknown[]> = {};
  const subscriptions = new Map<number, string>();

  ws.onmessage = (event) => {
    const text = String(event.data);
    if (text === 'PING' || text === 'PONG') return;
    const message = JSON.parse(text);
    const topic = subscriptions.get(message.id);

    if (topic && message.result?.type === 'data') {
      (events[topic] ??= []).push(message.result.data);
      return;
    }

    pending.get(message.id)?.(message);
  };

  await new Promise((resolve) => (ws.onopen = resolve));
  ws.send(JSON.stringify({ method: 'connectionParams', data: { token } }));

  const call: TCall = (method, path, input) =>
    new Promise((resolve) => {
      const id = nextId++;
      pending.set(id, resolve);
      ws.send(JSON.stringify({ id, method, params: { path, input } }));
    });

  // the subscription's own answer (started, or an error) goes to the caller
  const subscribe = (path: string) =>
    new Promise((resolve) => {
      const id = nextId++;
      subscriptions.set(id, path);
      pending.set(id, resolve);
      ws.send(JSON.stringify({ id, method: 'subscription', params: { path } }));
    });

  return { base, token, ws, call, subscribe, events };
};

const upload = async (base: string, token: string, name: string, bytes: Uint8Array) => {
  const response = await fetch(`${base}/upload`, {
    method: 'POST',
    headers: {
      'x-token': token,
      'x-file-name': encodeURIComponent(name),
      'content-length': String(bytes.byteLength)
    },
    body: bytes
  });

  return { status: response.status, body: await response.json() };
};

const run = async (base: string) => {
  const { token, ws, call, subscribe, events } = await connect(base);
  const results: Record<string, unknown> = {};
  const handshake = await call('query', 'others.handshake');

  results.handshake = handshake;
  const joined = await call('query', 'others.joinServer', {
    handshakeHash: handshake.result.data.handshakeHash
  });
  results.joinServer = joined;
  results.renewToken = await call('mutation', 'users.renewToken');

  if (scenario === 'chat') {
    const own = joined.result.data.ownUserId;
    const other = joined.result.data.users.find(
      (user: { id: number }) => user.id !== own && user.id !== 1
    );

    results.historyBefore = await call('query', 'messages.get', { channelId: 1, limit: 5 });
    results.emptyMessage = await call('mutation', 'messages.send', { channelId: 1, content: '<p> </p>' });
    results.scriptOnly = await call('mutation', 'messages.send', { channelId: 1, content: '<script>x</script>' });
    results.unknownChannel = await call('query', 'messages.get', { channelId: 9999 });

    const file = await upload(base, token, 'notes ü.txt', new TextEncoder().encode('hello from compare'));
    results.upload = file;

    results.send = await call('mutation', 'messages.send', {
      channelId: 1,
      content: '<p>Hello <strong>world</strong><script>bad()</script> <a href="https://example.com" target="_blank">link</a></p>',
      files: [file.body.id]
    });
    results.historyAfter = await call('query', 'messages.get', { channelId: 1, limit: 2 });

    const stored = results.historyAfter as any;
    const attachment = stored.result?.data?.messages?.[0]?.files?.[0];

    if (attachment) {
      const response = await fetch(`${base}/public/${encodeURIComponent(attachment.name)}`);
      results.publicFile = {
        status: response.status,
        type: response.headers.get('content-type'),
        disposition: response.headers.get('content-disposition'),
        etag: response.headers.get('etag'),
        cache: response.headers.get('cache-control'),
        body: await response.text()
      };
    }

    results.openDm = other ? await call('mutation', 'dms.open', { userId: other.id }) : 'no other user';
    results.openDmAgain = other ? await call('mutation', 'dms.open', { userId: other.id }) : 'no other user';
    results.dmWithSelf = await call('mutation', 'dms.open', { userId: own });
    results.unknownProcedure = await call('query', 'nothing.here');
  }

  if (scenario === 'threads') {
    const own = joined.result.data.ownUserId;
    const other = joined.result.data.users.find(
      (user: { id: number }) => user.id !== own && user.id !== 1
    );
    const topics = [
      'messages.onNew',
      'messages.onUpdate',
      'messages.onDelete',
      'messages.onTyping',
      'messages.onThreadReplyCountUpdate',
      'threads.onFollowUpdate',
      'channels.onReadStateUpdate',
      'channels.onReadStateDelta'
    ];

    for (const topic of topics) results[`subscribe ${topic}`] = await subscribe(topic);

    const root = await call('mutation', 'messages.send', { channelId: 2, content: '<p>thread root</p>' });
    const rootId = root.result?.data;
    results.root = root;
    results.reply = await call('mutation', 'messages.send', {
      channelId: 2,
      parentMessageId: rootId,
      content: `<p>hi <span data-type="mention" data-user-id="${other?.id}" class="mention">@x</span></p>`
    });
    results.replyToReply = await call('mutation', 'messages.send', {
      channelId: 2,
      parentMessageId: results.reply && (results.reply as any).result?.data,
      content: '<p>nested</p>'
    });
    results.wrongChannelParent = await call('mutation', 'messages.send', {
      channelId: 1,
      parentMessageId: rootId,
      content: '<p>x</p>'
    });
    const replyId = (results.reply as any).result?.data;

    results.thread = await call('query', 'messages.getThread', { parentMessageId: rootId });
    results.threadOfReply = await call('query', 'messages.getThread', { parentMessageId: replyId });
    results.followed = await call('query', 'threads.getFollowed', {});
    results.unfollow = await call('mutation', 'threads.setFollow', { parentMessageId: rootId, follow: false });
    results.follow = await call('mutation', 'threads.setFollow', { parentMessageId: rootId, follow: true });
    results.markThread = await call('mutation', 'threads.markAsRead', { parentMessageId: rootId });
    results.edit = await call('mutation', 'messages.edit', { messageId: replyId, content: '<p>edited <em>reply</em></p>' });
    results.editEmpty = await call('mutation', 'messages.edit', { messageId: replyId, content: '<p></p>' });
    results.react = await call('mutation', 'messages.toggleReaction', { messageId: rootId, emoji: 'fox' });
    results.reactCharacter = await call('mutation', 'messages.toggleReaction', { messageId: rootId, emoji: '🦊' });
    results.reactUnknown = await call('mutation', 'messages.toggleReaction', { messageId: rootId, emoji: 'Not An Emoji!' });
    results.unreact = await call('mutation', 'messages.toggleReaction', { messageId: rootId, emoji: 'fox' });
    results.pin = await call('mutation', 'messages.togglePin', { messageId: rootId });
    results.pinReply = await call('mutation', 'messages.togglePin', { messageId: replyId });
    results.pinned = await call('query', 'messages.getPinned', { channelId: 2 });
    results.getOne = await call('query', 'messages.getOne', { messageId: rootId });
    results.getMissing = await call('query', 'messages.getOne', { messageId: 99999 });
    results.typing = await call('mutation', 'messages.signalTyping', { channelId: 2, parentMessageId: rootId });
    results.markChannel = await call('mutation', 'channels.markAsRead', { channelId: 2 });
    results.deleteReply = await call('mutation', 'messages.delete', { messageId: replyId });
    results.threadAfter = await call('query', 'messages.getThread', { parentMessageId: rootId });
    results.history = await call('query', 'messages.get', { channelId: 2, limit: 3 });

    await new Promise((resolve) => setTimeout(resolve, 500));
    results.events = events;
  }

  ws.close();
  return results;
};

const VOLATILE = new Set([
  'handshakeHash',
  'serverVersion',
  'token',
  '_accessToken',
  '_accessTokenExpiresAt',
  'status',
  'path',
  // tRPC adds error stacks outside production; the reference runs as a dev server here
  'stack'
]);

// rows written during the run carry the time they were written
const RUN_STARTED = Date.now() - 1000;

const normalize = (value: unknown, key = ''): unknown => {
  if (Array.isArray(value)) return value.map((item) => normalize(item));
  if (value && typeof value === 'object') {
    return Object.fromEntries(
      Object.entries(value)
        .filter(([inner]) => !VOLATILE.has(inner))
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([inner, item]) => [inner, normalize(item, inner)])
    );
  }
  if (typeof value === 'number' && value >= RUN_STARTED && value < RUN_STARTED + 3_600_000) {
    return '<time of this run>';
  }
  if (key === 'id' && typeof value === 'string' && /^[0-9a-f-]{36}$/.test(value)) {
    return '<temporary id>';
  }
  return value;
};

const differences: string[] = [];

const diff = (a: unknown, b: unknown, path: string) => {
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length !== b.length) differences.push(`${path}: length ${a.length} vs ${b.length}`);
    for (let i = 0; i < Math.min(a.length, b.length); i++) diff(a[i], b[i], `${path}[${i}]`);
    return;
  }
  if (a && b && typeof a === 'object' && typeof b === 'object') {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
    for (const key of keys) {
      if (!(key in a)) differences.push(`${path}.${key}: only in rust`);
      else if (!(key in b)) differences.push(`${path}.${key}: only in reference`);
      else diff((a as never)[key], (b as never)[key], `${path}.${key}`);
    }
    return;
  }
  if (JSON.stringify(a) !== JSON.stringify(b)) {
    differences.push(`${path}: ${JSON.stringify(a)} vs ${JSON.stringify(b)}`);
  }
};

const [reference, rust] = await Promise.all([run(referenceUrl), run(rustUrl)]);

diff(normalize(reference), normalize(rust), '');

if (differences.length === 0) {
  console.log(`identical after normalizing (${scenario}):`, Object.keys(reference).join(', '));
} else {
  console.log(`${differences.length} difference(s) (reference vs rust):`);
  for (const line of differences.slice(0, 80)) console.log(' ', line);
  process.exitCode = 1;
}
