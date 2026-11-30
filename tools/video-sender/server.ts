// Serves the video sender page: a browser client that joins voice on the local dev server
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

const build = async () => {
  const result = await Bun.build({
    entrypoints: [join(here, 'page.ts')],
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

const page = await build();

Bun.serve({
  hostname: '127.0.0.1',
  port: Number(process.env.PORT ?? 8768),
  fetch(req) {
    const url = new URL(req.url);

    if (url.pathname === '/') return new Response(Bun.file(join(here, 'index.html')));

    if (url.pathname === '/page.js') {
      return new Response(page, { headers: { 'content-type': 'text/javascript' } });
    }

    if (url.pathname === '/config.json') {
      const account = url.searchParams.get('account') ?? '2';

      return Response.json({
        server: devEnv.ACCORDANCE_TEST_URL,
        identity: devEnv[`ACCORDANCE_TEST_IDENTITY_${account}`],
        password: devEnv[`ACCORDANCE_TEST_PASSWORD_${account}`]
      });
    }

    return new Response('not found', { status: 404 });
  }
});

console.log('video sender listening on http://127.0.0.1:8768/');
