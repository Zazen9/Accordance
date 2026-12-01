// Run with Bun against a fresh, disposable reference backend on port 4998.
// The two newly registered accounts and all message contents are synthetic.
import assert from 'node:assert/strict';
import { createTRPCUntypedClient, createWSClient, wsLink } from '../../../accordance/apps/client/node_modules/@trpc/client';

const origin = 'http://127.0.0.1:4998';
const run = crypto.randomUUID();
const sockets: ReturnType<typeof createWSClient>[] = [];

async function connect(name: string) {
  const response = await fetch(origin + '/login', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ identity: `chat-fixture-${name}-${run}`, password: crypto.randomUUID() }),
  });
  assert.equal(response.status, 200, 'test account login');
  const { token } = await response.json();
  const socket = createWSClient({ url: 'ws://127.0.0.1:4998/', connectionParams: { token } });
  sockets.push(socket);
  const client = createTRPCUntypedClient({ links: [wsLink({ client: socket })] });
  const { handshakeHash, serverVersion } = await client.query('others.handshake') as any;
  const joined = await client.query('others.joinServer', { handshakeHash, clientVersion: 'chat-fixture' }) as any;
  const channel = joined.channels.find((channel: any) => channel.type === 'TEXT' && !channel.isDm);
  assert.ok(channel, 'reference server has a text channel');
  return { client, token, channelId: channel.id, serverVersion };
}

try {
  const writer = await connect('writer');
  const reader = await connect('reader');
  const channelId = writer.channelId;
  assert.equal(channelId, reader.channelId);

  let started: () => void;
  const ready = new Promise<void>(resolve => { started = resolve; });
  const events: any[] = [];
  const subscription = reader.client.subscription('messages.onNew', undefined, {
    onStarted: () => started(),
    onData: message => events.push(message),
    onError: () => { process.exitCode = 1; },
  });
  const timeout = setTimeout(() => {
    console.error('Timed out capturing chat fixtures');
    process.exit(1);
  }, 10000);

  try {
    await ready;
    const seed = await reader.client.query('messages.get', { channelId, limit: 1 }) as any;
    assert.equal(seed.messages[0]?.content, '<p>Welcome to Accordance!</p>', 'capture requires a fresh backend');
    assert.equal(seed.nextCursor, null, 'capture requires only the seeded message');

    const firstId = await writer.client.mutation('messages.send', {
      channelId,
      content: '<p>Fixture: first message &amp; history.</p>',
    });

    const upload = await fetch(origin + '/upload', {
      method: 'POST',
      headers: {
        'content-type': 'application/octet-stream',
        'x-file-name': 'fixture.txt',
        'x-file-type': 'text/plain',
        'x-token': writer.token,
      },
      body: 'Synthetic attachment fixture.\n',
    });
    assert.equal(upload.status, 200, 'attachment upload');
    const uploaded = await upload.json();
    assert.equal(typeof uploaded.id, 'string', 'temporary file ID');

    const secondId = await writer.client.mutation('messages.send', {
      channelId,
      content: '<p>Fixture: live reply with attachment.</p>',
      files: [uploaded.id],
      replyToMessageId: firstId,
    });
    const latest = await reader.client.query('messages.get', { channelId, limit: 1 }) as any;
    const older = await reader.client.query('messages.get', { channelId, limit: 1, cursor: latest.nextCursor }) as any;
    while (!events.some(event => event.id === secondId)) await Bun.sleep(10);

    assert.equal(latest.messages[0].id, secondId);
    assert.equal(latest.messages[0].files.length, 1);
    assert.equal(older.messages[0].id, firstId);
    const oldest = await reader.client.query('messages.get', { channelId, limit: 1, cursor: older.nextCursor }) as any;
    assert.equal(oldest.messages[0].id, seed.messages[0].id);
    assert.equal(oldest.nextCursor, null);

    const fixture = { serverVersion: writer.serverVersion, latest, older, oldest,
      onNew: events.find(event => event.id === secondId) };
    const json = JSON.stringify(fixture, (key, value) => /token|secret|password|hash/i.test(key) ? undefined : value, 2);
    await Bun.write(new URL('./reference-chat.json', import.meta.url), json + '\n');
    console.log('Captured three history pages and a live reply with attachment');
  } finally {
    clearTimeout(timeout);
    subscription.unsubscribe();
  }
} finally {
  for (const socket of sockets) socket.close();
}
