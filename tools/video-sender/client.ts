// What the test pages share: a minimal tRPC v11 WebSocket client and the steps to sign in
// to the dev server and join a voice channel with mediasoup-client.
import { Device } from 'mediasoup-client';

// tRPC v11 over WebSocket, the subset these pages need: queries and mutations
export class Trpc {
  #socket: WebSocket;
  #next = 1;
  #pending = new Map<number, { resolve: (value: any) => void; reject: (error: Error) => void }>();

  private constructor(socket: WebSocket) {
    this.#socket = socket;
    socket.onmessage = (event) => {
      if (event.data === 'PING') return socket.send('PONG');

      const message = JSON.parse(event.data);
      const pending = this.#pending.get(message.id);

      if (!pending) return;

      this.#pending.delete(message.id);

      if (message.error) pending.reject(new Error(message.error.message));
      else pending.resolve(message.result?.data);
    };
  }

  static async connect(server: string, token: string) {
    const url = new URL(server);

    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    // the trailing slash matters: without a path the server answers 400
    url.pathname = '/';
    url.search = '?connectionParams=1';

    const socket = new WebSocket(url);

    await new Promise((resolve, reject) => {
      socket.onopen = resolve;
      socket.onerror = () => reject(new Error('WebSocket failed'));
    });
    socket.send(JSON.stringify({ method: 'connectionParams', data: { token } }));

    return new Trpc(socket);
  }

  #call(method: 'query' | 'mutation', path: string, input?: unknown): Promise<any> {
    const id = this.#next++;

    return new Promise((resolve, reject) => {
      this.#pending.set(id, { resolve, reject });
      this.#socket.send(JSON.stringify({ id, method, params: { path, input } }));
    });
  }

  query(path: string, input?: unknown) {
    return this.#call('query', path, input);
  }

  mutation(path: string, input?: unknown) {
    return this.#call('mutation', path, input);
  }

  close() {
    this.#socket.close();
  }
}

// signs in with a test account from tools/dev-server.env.example (served by server.ts),
// joins the server and a voice channel (the first one unless `channelId`), and loads a
// mediasoup Device with the router's capabilities
export const joinVoice = async ({
  account,
  channelId,
  clientVersion,
  log
}: {
  account: string;
  channelId: string | null;
  clientVersion: string;
  log: (line: string) => void;
}) => {
  const config = await (await fetch(`/config.json?account=${account}`)).json();
  const login = await fetch(`${config.server}/login`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ identity: config.identity, password: config.password })
  });

  if (!login.ok) throw new Error(`login: ${login.status} ${await login.text()}`);

  const { token } = await login.json();
  const trpc = await Trpc.connect(config.server, token);
  const { handshakeHash } = await trpc.query('others.handshake');
  const joined = await trpc.query('others.joinServer', { handshakeHash, clientVersion });
  const channel = channelId
    ? joined.channels.find((c: any) => String(c.id) === channelId)
    : joined.channels.find((c: any) => c.type === 'VOICE' && !c.isDm);

  if (!channel) throw new Error('no voice channel');

  log(`signed in as user ${joined.ownUserId}; joining "${channel.name}" (${channel.id})`);

  const { routerRtpCapabilities } = await trpc.mutation('voice.join', {
    channelId: channel.id,
    state: { micMuted: true, soundMuted: false }
  });
  const device = new Device();

  await device.load({ routerRtpCapabilities });

  return { trpc, joined, channel, device };
};
