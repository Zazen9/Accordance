// Serves the video sender page (/) and the video viewer page (/viewer.html): a browser client that joins voice on the local dev server
// and sends a test video (an animated canvas) through the real mediasoup-client, as the
// React client sends a webcam. Local only: binds 127.0.0.1.
//
//   bun tools/video-sender/server.ts        then open http://127.0.0.1:8768/
//
// The page signs in with a test account from tools/dev-server.env.example (?account=2 by
// default), so it is for the dev server only.
import { createRequire } from 'module';
import { join, resolve } from 'path';

const here = import.meta.dir;
const accordance = resolve(here, '../../../accordance');
const clientRequire = createRequire(join(accordance, 'apps/client/package.json'));
const mediasoupClient = clientRequire.resolve('mediasoup-client');

const devEnv = Object.fromEntries(
  (await Bun.file(join(here, '..', 'dev-server.env.example')).text())
    .split('\n')
    .filter((line) => line && !line.startsWith('#') && line.includes('='))
    .map((line) => line.split('=', 2).map((part) => part.trim()))
);

const build = async (entry: string) => {
  const result = await Bun.build({
    entrypoints: [join(here, entry)],
    target: 'browser',
    plugins: [
      {
        name: 'mediasoup-client from the Accordance checkout',
        setup(builder) {
          builder.onResolve({ filter: /^mediasoup-client$/ }, () => ({ path: mediasoupClient }));
        }
      }
    ]
  });

  if (!result.success) throw new AggregateError(result.logs, 'page build failed');

  return result.outputs[0].text();
};

const page = await build('page.ts');
const viewer = await build('viewer.ts');
const port = Number(process.env.PORT ?? 8768);

Bun.serve({
  hostname: '127.0.0.1',
  port,
  async fetch(req) {
    const url = new URL(req.url);

    if (url.pathname === '/') return new Response(Bun.file(join(here, 'index.html')));

    if (url.pathname === '/page.js') {
      return new Response(page, { headers: { 'content-type': 'text/javascript' } });
    }

    if (url.pathname === '/viewer.html') return new Response(Bun.file(join(here, 'viewer.html')));

    if (url.pathname === '/viewer.js') {
      return new Response(viewer, { headers: { 'content-type': 'text/javascript' } });
    }

    if (url.pathname === '/test-pattern.webm') {
      return new Response(Bun.file(join(here, 'test-pattern.webm')), {
        headers: { 'content-type': 'video/webm', 'cache-control': 'no-store' }
      });
    }

    if (url.pathname === '/test-pattern-60.webm') {
      return new Response(Bun.file(join(here, 'test-pattern-60.webm')), {
        headers: { 'content-type': 'video/webm', 'cache-control': 'no-store' }
      });
    }

    if (url.pathname === '/test-pattern-4k.webm' && process.env.ACCORDANCE_4K_FIXTURE) {
      return new Response(Bun.file(process.env.ACCORDANCE_4K_FIXTURE), {
        headers: { 'content-type': 'video/webm', 'cache-control': 'no-store' }
      });
    }

    if (url.pathname === '/av-timing.webm' && process.env.ACCORDANCE_AV_TIMING_FIXTURE) {
      return new Response(Bun.file(process.env.ACCORDANCE_AV_TIMING_FIXTURE), {
        headers: { 'content-type': 'video/webm', 'cache-control': 'no-store' }
      });
    }

    if (url.pathname === '/report' && req.method === 'POST') {
      const report = await req.json().catch(() => null);
      if (!report || !Array.isArray(report.layers)) return new Response('bad report', { status: 400 });

      console.log(`sender ${String(report.source).slice(0, 40)}: ${report.layers.join('; ').slice(0, 500)}`);
      return new Response(null, { status: 204 });
    }

    if (url.pathname === '/config.json') {
      const account = url.searchParams.get('account') ?? '2';

      return Response.json({
        server: process.env.ACCORDANCE_TEST_URL ?? devEnv.ACCORDANCE_TEST_URL,
        identity: devEnv[`ACCORDANCE_TEST_IDENTITY_${account}`],
        password: devEnv[`ACCORDANCE_TEST_PASSWORD_${account}`]
      });
    }

    return new Response('not found', { status: 404 });
  }
});

console.log(`video sender listening on http://127.0.0.1:${port}/`);
