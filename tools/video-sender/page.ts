// The video sender page (see server.ts): a minimal Accordance client in the browser that
// joins voice and sends an animated canvas through the real mediasoup-client.
import { Device } from 'mediasoup-client';

const params = new URLSearchParams(location.search);
const option = (name: string, fallback: string) => params.get(name) ?? fallback;
const width = Number(option('width', '640'));
const height = Number(option('height', '360'));
const fps = Number(option('fps', '30'));
const mode = option('mode', 'simulcast');
const codecName = option('codec', 'VP8');
const streamKind = option('kind', 'video');

const logElement = document.getElementById('log')!;
const log = (line: string) => {
  console.log(line);
  logElement.textContent += `${line}\n`;
};

// tRPC v11 over WebSocket, the subset this page needs: queries and mutations
class Trpc {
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

// an animated test picture: a moving block, the frame number and the time
const startCanvas = () => {
  const canvas = document.getElementById('canvas') as HTMLCanvasElement;
  const context = canvas.getContext('2d')!;
  let frame = 0;

  canvas.width = width;
  canvas.height = height;

  const draw = () => {
    frame += 1;
    context.fillStyle = `hsl(${(frame * 2) % 360} 40% 20%)`;
    context.fillRect(0, 0, width, height);
    context.fillStyle = '#f5c542';
    context.fillRect(((frame * 4) % (width + 80)) - 80, height / 2 - 40, 80, 80);
    context.fillStyle = '#fff';
    context.font = `${Math.round(height / 10)}px system-ui`;
    context.fillText(`frame ${frame}`, 20, height / 6);
    context.fillText(new Date().toISOString().slice(11, 23), 20, height - 20);
  };

  // ticks from a worker: a hidden page's own timers drop to once a second, a worker's do
  // not, so the picture keeps its frame rate when the browser window is in the background
  const ticker = new Worker(
    URL.createObjectURL(
      new Blob([`setInterval(() => postMessage(0), ${1000 / fps});`], { type: 'text/javascript' })
    )
  );

  ticker.onmessage = draw;
  draw();

  return { track: canvas.captureStream(fps).getVideoTracks()[0], stop: () => ticker.terminate() };
};

let stopAll: (() => Promise<void>) | undefined;

const start = async () => {
  const config = await (await fetch(`/config.json?account=${option('account', '2')}`)).json();
  const login = await fetch(`${config.server}/login`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ identity: config.identity, password: config.password })
  });

  if (!login.ok) throw new Error(`login: ${login.status} ${await login.text()}`);

  const { token } = await login.json();
  const trpc = await Trpc.connect(config.server, token);
  const { handshakeHash } = await trpc.query('others.handshake');
  const joined = await trpc.query('others.joinServer', { handshakeHash, clientVersion: 'video-sender' });
  const channel = params.has('channel')
    ? joined.channels.find((c: any) => String(c.id) === params.get('channel'))
    : joined.channels.find((c: any) => c.type === 'VOICE' && !c.isDm);

  if (!channel) throw new Error('no voice channel');

  log(`signed in as user ${joined.ownUserId}; joining "${channel.name}" (${channel.id})`);

  const { routerRtpCapabilities } = await trpc.mutation('voice.join', {
    channelId: channel.id,
    state: { micMuted: true, soundMuted: false }
  });
  const device = new Device();

  await device.load({ routerRtpCapabilities });

  const transportOptions = await trpc.mutation('voice.createProducerTransport');
  const transport = device.createSendTransport(transportOptions);

  transport.on('connect', ({ dtlsParameters }, callback, errback) => {
    trpc.mutation('voice.connectProducerTransport', { dtlsParameters }).then(callback, errback);
  });
  transport.on('produce', ({ rtpParameters, appData }, callback, errback) => {
    trpc
      .mutation('voice.produce', {
        transportId: transport.id,
        kind: appData.kind,
        rtpParameters,
        qualityLayers: appData.qualityLayers
      })
      .then((id: string) => callback({ id }), errback);
  });

  const picture = startCanvas();
  // what this device can send, as the React client picks its webcam and screen codecs
  const codecs = device.sendRtpCapabilities.codecs ?? [];
  let options: any;

  if (mode === 'simulcast') {
    // what the React client does for a webcam when VP8 is available
    const encodings = [
      { maxBitrate: 150_000, scaleResolutionDownBy: 4 },
      { maxBitrate: 500_000, scaleResolutionDownBy: 2 },
      { maxBitrate: 1_500_000, scaleResolutionDownBy: 1 }
    ];
    const qualityLayers = encodings.map((_, index) => ({
      spatialLayer: index,
      label: ['Low', 'Medium', 'High'][index]
    }));

    options = {
      track: picture.track,
      codec: codecs.find((c) => c.mimeType.toLowerCase() === 'video/vp8'),
      encodings,
      appData: { kind: streamKind, qualityLayers }
    };
  } else {
    // `H264-high` picks an H264 High profile (profile-level-id 64...), as the React client's
    // screen share codec setting can
    const high = codecName.toLowerCase() === 'h264-high';
    const mimeType = high ? 'video/h264' : `video/${codecName.toLowerCase()}`;
    const codec = codecs.find(
      (c) =>
        c.mimeType.toLowerCase() === mimeType &&
        (!high || String(c.parameters?.['profile-level-id'] ?? '').startsWith('64'))
    );

    if (!codec) throw new Error(`the browser and server share no ${codecName}`);

    options = { track: picture.track, codec, appData: { kind: streamKind } };
  }

  const producer = await transport.produce(options);
  const sent = producer.rtpParameters.codecs[0];

  log(
    `sending ${streamKind} ${width}x${height}@${fps} as ${sent.mimeType}` +
      `${sent.parameters?.['profile-level-id'] ? ` ${sent.parameters['profile-level-id']}` : ''}` +
      `, ${producer.rtpParameters.encodings?.length ?? 1} encoding(s); producer ${producer.id}`
  );

  // each layer as the browser sends it, and why it holds one back
  const statsElement = document.getElementById('stats')!;
  const stats = setInterval(async () => {
    const report = await producer.getStats();
    const layers: string[] = [];
    let frames = 0;

    report.forEach((entry: any) => {
      if (entry.type !== 'outbound-rtp') return;

      frames += entry.framesEncoded ?? 0;
      layers.push(
        `${entry.rid ?? 'single'}: ${entry.frameWidth ?? 0}x${entry.frameHeight ?? 0} ` +
          `${entry.framesPerSecond ?? 0} fps, ${entry.active === false ? 'inactive' : 'active'}` +
          `, limited by ${entry.qualityLimitationReason ?? 'none'}`
      );
    });
    document.title = `Video sender: ${frames} frames encoded`;
    statsElement.textContent = layers.sort().join('\n');
  }, 1000);

  stopAll = async () => {
    clearInterval(stats);
    producer.close();
    picture.stop();
    picture.track.stop();
    await trpc.mutation('voice.leave').catch(() => {});
    transport.close();
    trpc.close();
    log('stopped and left');
  };
};

const startButton = document.getElementById('start') as HTMLButtonElement;
const stopButton = document.getElementById('stop') as HTMLButtonElement;

startButton.onclick = () => {
  startButton.disabled = true;
  start().then(
    () => {
      stopButton.disabled = false;
    },
    (error) => {
      log(`FAIL ${error.message}`);
      startButton.disabled = false;
    }
  );
};
stopButton.onclick = () => {
  stopButton.disabled = true;
  stopAll?.().finally(() => {
    startButton.disabled = false;
  });
};

if (params.has('autostart')) startButton.click();
