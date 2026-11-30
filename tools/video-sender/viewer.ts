// The video viewer page (see server.ts): joins voice on the dev server and shows the first
// remote webcam or screen share in a <video>, received through the real mediasoup-client
// as the React client receives it. Reports what the browser decodes and shows each second,
// to the page and to the server's console, to check the desktop app's streams in Chrome.
import { joinVoice } from './client';

const params = new URLSearchParams(location.search);
const logElement = document.getElementById('log')!;
const statsElement = document.getElementById('stats')!;
const video = document.getElementById('video') as HTMLVideoElement;
const log = (line: string) => {
  console.log(line);
  logElement.textContent += `${line}\n`;
};

const start = async () => {
  const { trpc, joined, device } = await joinVoice({
    account: params.get('account') ?? '2',
    channelId: params.get('channel'),
    clientVersion: 'video-viewer',
    log
  });
  const transport = device.createRecvTransport(await trpc.mutation('voice.createConsumerTransport'));

  transport.on('connect', ({ dtlsParameters }, callback, errback) => {
    trpc.mutation('voice.connectConsumerTransport', { dtlsParameters }).then(callback, errback);
  });

  // the producers in the channel, polled: this page does not need subscriptions
  let consumer: Awaited<ReturnType<typeof transport.consume>> | undefined;

  while (!consumer) {
    const producers = await trpc.query('voice.getProducers');
    const [kind, remoteId] =
      producers.remoteScreenIds?.length > 0
        ? ['screen', producers.remoteScreenIds[0]]
        : producers.remoteVideoIds?.length > 0
          ? ['video', producers.remoteVideoIds[0]]
          : [undefined, undefined];

    if (kind && remoteId !== joined.ownUserId) {
      const consumed = await trpc.mutation('voice.consume', {
        kind,
        remoteId,
        rtpCapabilities: device.rtpCapabilities
      });

      consumer = await transport.consume({
        id: consumed.consumerId,
        producerId: consumed.producerId,
        kind: 'video',
        rtpParameters: consumed.consumerRtpParameters
      });
      log(
        `receiving ${kind} from user ${remoteId} as ${consumed.consumerRtpParameters.codecs[0].mimeType}` +
          ` ${consumed.consumerRtpParameters.codecs[0].parameters?.['profile-level-id'] ?? ''}`
      );
    } else {
      await new Promise((resolve) => setTimeout(resolve, 1000));
    }
  }

  video.srcObject = new MediaStream([consumer.track]);
  await video.play();

  // frames actually presented on screen, as the compositor shows them
  let shown = 0;
  const onFrame: VideoFrameRequestCallback = () => {
    shown += 1;
    video.requestVideoFrameCallback(onFrame);
  };

  video.requestVideoFrameCallback(onFrame);

  let lastDecoded = 0;
  let lastDropped = 0;

  setInterval(async () => {
    const report = await consumer!.getStats();
    let line = '';

    report.forEach((entry: any) => {
      if (entry.type !== 'inbound-rtp') return;

      const decoded = entry.framesDecoded ?? 0;
      const dropped = entry.framesDropped ?? 0;

      line =
        `${entry.frameWidth ?? 0}x${entry.frameHeight ?? 0}, decoded ${decoded - lastDecoded}/s, ` +
        `shown ${shown}/s, dropped ${dropped - lastDropped}, decoder ${entry.decoderImplementation ?? '?'}` +
        `${entry.powerEfficientDecoder ? ' (hardware)' : ''}, keyframes ${entry.keyFramesDecoded ?? 0}`;
      lastDecoded = decoded;
      lastDropped = dropped;
    });
    shown = 0;
    statsElement.textContent = line;
    document.title = `Video viewer: ${line.split(',').slice(0, 3).join(',')}`;
    fetch('/report', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ source: 'viewer', layers: [line] })
    });
  }, 1000);
};

start().catch((error) => log(`FAIL ${error.message}`));
