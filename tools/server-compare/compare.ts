// signs the same test account into two servers that share a copy of one database (the
// reference TypeScript server and the Rust server) and diffs what each procedure answers.
// usage: bun tools/server-compare/compare.ts http://127.0.0.1:4997 http://127.0.0.1:4996
// values that legitimately differ per call (handshake hashes, versions, signed-link
// expiries, presence) are normalized before comparing

const [referenceUrl, rustUrl] = process.argv.slice(2);

if (!referenceUrl || !rustUrl) {
  console.error('usage: compare.ts <reference url> <rust url>');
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

type TCall = { method: 'query' | 'mutation'; path: string; input?: unknown };

const run = async (base: string, calls: (hash: string) => TCall[]) => {
  const response = await fetch(`${base}/login`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ identity, password })
  });
  const { token } = (await response.json()) as { token: string };
  const ws = new WebSocket(`${base.replace(/^http/, 'ws')}/?connectionParams=1`);
  let nextId = 1;
  const pending = new Map<number, (value: unknown) => void>();

  ws.onmessage = (event) => {
    const message = JSON.parse(String(event.data));
    pending.get(message.id)?.(message);
  };

  await new Promise((resolve) => (ws.onopen = resolve));
  ws.send(JSON.stringify({ method: 'connectionParams', data: { token } }));

  const call = (method: string, path: string, input?: unknown) =>
    new Promise<Record<string, unknown>>((resolve) => {
      const id = nextId++;
      pending.set(id, resolve as (value: unknown) => void);
      ws.send(JSON.stringify({ id, method, params: { path, input } }));
    });

  const results: Record<string, unknown> = {};
  const handshake = (await call('query', 'others.handshake')) as {
    result: { data: { handshakeHash: string } };
  };

  results['others.handshake'] = handshake;

  for (const { method, path, input } of calls(handshake.result.data.handshakeHash)) {
    results[path] = await call(method, path, input);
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
  'status'
]);

const normalize = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(normalize);
  if (value && typeof value === 'object') {
    return Object.fromEntries(
      Object.entries(value)
        .filter(([key]) => !VOLATILE.has(key))
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([key, inner]) => [key, normalize(inner)])
    );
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

const calls = (hash: string): TCall[] => [
  { method: 'query', path: 'others.joinServer', input: { handshakeHash: hash } },
  { method: 'mutation', path: 'users.renewToken' }
];

const [reference, rust] = await Promise.all([run(referenceUrl, calls), run(rustUrl, calls)]);

diff(normalize(reference), normalize(rust), '');

if (differences.length === 0) {
  console.log('identical after normalizing:', Object.keys(reference).join(', '));
} else {
  console.log(`${differences.length} difference(s) (reference vs rust):`);
  for (const line of differences.slice(0, 80)) console.log(' ', line);
  process.exitCode = 1;
}
