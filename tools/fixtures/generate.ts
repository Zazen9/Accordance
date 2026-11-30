// Generates the fixtures the mediasoup-signaling tests compare against, by running the
// real mediasoup-client 3.26 logic (and a real mediasoup worker for the server side) on
// SDP captured from a real WebRTC engine.
//
//   bun tools/fixtures/generate.ts <engine>
//
// <engine> names the captured inputs in tools/fixtures/inputs (for example `chromium`):
//   <engine>-send.json        probes and a send offer, from the capture page
//   <engine>-server.json      router capabilities, transports and a consumer, made here
//                             once and reused so the output stays stable
//   <engine>-recv-offer.json  the receive offer made here, for the capture page to answer
//   <engine>-recv-answer.json the engine's answer to it, from the capture page
//
// The steps below mirror Device.load(), Chrome111.send() and Chrome111.receive() line for
// line; the reference paths are noted at each step.
import { createRequire } from 'module';
import { dirname, join, resolve } from 'path';

const engine = process.argv[2];

if (!engine || !/^[a-z0-9-]+$/.test(engine)) {
  console.error('usage: bun tools/fixtures/generate.ts <engine>');
  process.exit(1);
}

const here = import.meta.dir;
const inputs = join(here, 'inputs');
const accordance = resolve(here, '../../../accordance');

const serverRequire = createRequire(join(accordance, 'apps/server/package.json'));
const clientRequire = createRequire(join(accordance, 'apps/client/package.json'));
const mediasoupClientLib = dirname(clientRequire.resolve('mediasoup-client'));
const libRequire = createRequire(join(mediasoupClientLib, 'index.js'));

const mediasoup = serverRequire('mediasoup');
const ortc = libRequire('./ortc.js');
const ortcUtils = libRequire('./handlers/ortc/utils.js');
const commonUtils = libRequire('./handlers/sdp/commonUtils.js');
const unifiedPlanUtils = libRequire('./handlers/sdp/unifiedPlanUtils.js');
const { RemoteSdp } = libRequire('./handlers/sdp/RemoteSdp.js');
const sdpTransform = libRequire('sdp-transform');
const mediasoupClientVersion = libRequire('../package.json').version;

const clone = <T>(value: T): T => (value === undefined ? value : structuredClone(value));

const readInput = async (name: string) => {
  const file = Bun.file(join(inputs, `${engine}-${name}.json`));

  return (await file.exists()) ? file.json() : undefined;
};

const writeInput = (name: string, value: unknown) =>
  Bun.write(join(inputs, `${engine}-${name}.json`), JSON.stringify(value, null, 2) + '\n');

// accordance/apps/server/src/runtimes/voice.ts, defaultRouterOptions. Kept in step by hand;
// the fixture records the capabilities it produced, so a drift shows up as a diff
const mediaCodecs = [
  { kind: 'video', mimeType: 'video/VP9', clockRate: 90000, parameters: { 'profile-id': 0, 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/VP8', clockRate: 90000, parameters: { 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/H264', clockRate: 90000, parameters: { 'packetization-mode': 1, 'profile-level-id': '42e01f', 'level-asymmetry-allowed': 1, 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/H264', clockRate: 90000, parameters: { 'packetization-mode': 1, 'profile-level-id': '640032', 'level-asymmetry-allowed': 1, 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/H264', clockRate: 90000, parameters: { 'packetization-mode': 1, 'profile-level-id': '4d0032', 'level-asymmetry-allowed': 1, 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/AV1', clockRate: 90000, parameters: { 'x-google-start-bitrate': 2000 } },
  { kind: 'audio', mimeType: 'audio/opus', clockRate: 48000, channels: 2, parameters: { useinbandfec: 1, usedtx: 1, stereo: 1, 'sprop-stereo': 1, maxplaybackrate: 48000, maxaveragebitrate: 128000 } }
];

// accordance/apps/client/src/components/voice-provider/index.tsx, the microphone producer
const codecOptions = {
  opusStereo: false,
  opusFec: true,
  opusDtx: false,
  opusMaxPlaybackRate: 48000,
  opusMaxAverageBitrate: 128000
};

// handlers/Chrome111.js, getLocalRtpCapabilities()
const getLocalRtpCapabilities = (sdpObject: unknown) => {
  const caps = commonUtils.extractRtpCapabilities({ sdpObject });

  ortc.validateAndNormalizeRtpCapabilities(caps);
  ortcUtils.addNackSupportForOpus(caps);

  return caps;
};

// Device.js, load()
const loadDevice = (routerRtpCapabilities: unknown, recvProbe: string, sendProbe: string) => {
  const router = clone(routerRtpCapabilities);

  ortc.validateAndNormalizeRtpCapabilities(router);

  const nativeRecv = clone(getLocalRtpCapabilities(sdpTransform.parse(recvProbe)));
  const nativeRecvSnapshot = clone(nativeRecv);

  ortc.validateAndNormalizeRtpCapabilities(nativeRecv);

  const nativeSend = clone(getLocalRtpCapabilities(sdpTransform.parse(sendProbe)));
  const nativeSendSnapshot = clone(nativeSend);

  ortc.validateAndNormalizeRtpCapabilities(nativeSend);

  const recvExtended = ortc.getExtendedRtpCapabilities(nativeRecv, router, false);
  const recvRtpCapabilities = ortc.getRecvRtpCapabilities(recvExtended);

  ortc.validateAndNormalizeRtpCapabilities(recvRtpCapabilities);

  const sendExtended = ortc.getExtendedRtpCapabilities(nativeSend, router, false);
  const sendRtpCapabilities = ortc.getSendRtpCapabilities(sendExtended);

  ortc.validateAndNormalizeRtpCapabilities(sendRtpCapabilities);

  return {
    router,
    nativeRecvRtpCapabilities: nativeRecvSnapshot,
    nativeSendRtpCapabilities: nativeSendSnapshot,
    recvRtpCapabilities,
    sendRtpCapabilities,
    canProduceAudio: ortc.canSend('audio', sendRtpCapabilities),
    getSendExtendedRtpCapabilities: (native: unknown) =>
      clone(ortc.getExtendedRtpCapabilities(native, router, false))
  };
};

type TTransport = { id: string; iceParameters: unknown; iceCandidates: unknown; dtlsParameters: any };

// handlers/Chrome111.js, send(), for one audio track with no encodings and Accordance's
// codec options; then Transport.produce() normalizes the parameters before sending them
const send = (device: ReturnType<typeof loadDevice>, transport: TTransport, captured: any) => {
  const remoteSdp = new RemoteSdp(clone(transport));
  const forcedLocalDtlsRole =
    transport.dtlsParameters.role && transport.dtlsParameters.role !== 'auto'
      ? transport.dtlsParameters.role === 'server' ? 'client' : 'server'
      : undefined;
  const mediaSectionIdx = remoteSdp.getNextMediaSectionIdx();
  let localSdpObject = sdpTransform.parse(captured.sendOffer);

  if (localSdpObject.extmapAllowMixed) remoteSdp.setSessionExtmapAllowMixed();

  const nativeRtpCapabilities = getLocalRtpCapabilities(localSdpObject);
  const extended = device.getSendExtendedRtpCapabilities(nativeRtpCapabilities);
  // the sending parameters share their codec `parameters` objects with these, so the codec
  // options applied below would show up here too; snapshot them as they are at this step
  const extendedSnapshot = clone(extended);
  const sendingRtpParameters = ortc.getSendingRtpParameters('audio', extended);

  sendingRtpParameters.codecs = ortc.reduceCodecs(sendingRtpParameters.codecs, undefined);

  const sendingRemoteRtpParameters = ortc.getSendingRemoteRtpParameters('audio', extended);

  sendingRemoteRtpParameters.codecs = ortc.reduceCodecs(sendingRemoteRtpParameters.codecs, undefined);

  // setupTransport()
  const localDtlsRole = forcedLocalDtlsRole ?? 'client';
  const dtlsParameters = commonUtils.extractDtlsParameters({ sdpObject: localSdpObject });

  dtlsParameters.role = localDtlsRole;
  remoteSdp.updateDtlsRole(localDtlsRole === 'client' ? 'server' : 'client');

  // after pc.setLocalDescription(offer)
  sendingRtpParameters.mid = captured.mid;
  localSdpObject = sdpTransform.parse(captured.sendLocal);

  const offerMediaObject = localSdpObject.media[mediaSectionIdx.idx];

  sendingRtpParameters.rtcp.cname = commonUtils.getCname({ offerMediaObject });
  sendingRtpParameters.msid = `${captured.streamId} ${captured.trackId}`;
  sendingRtpParameters.encodings = unifiedPlanUtils.getRtpEncodings({
    offerMediaObject,
    codecs: sendingRtpParameters.codecs
  });

  remoteSdp.send({
    offerMediaObject,
    reuseMid: mediaSectionIdx.reuseMid,
    offerRtpParameters: sendingRtpParameters,
    answerRtpParameters: sendingRemoteRtpParameters,
    codecOptions
  });

  const answerSdp = remoteSdp.getSdp();

  // Transport.js, produce()
  ortc.validateAndNormalizeRtpParameters(sendingRtpParameters);

  return {
    extendedRtpCapabilities: extendedSnapshot,
    dtlsParameters,
    rtpParameters: sendingRtpParameters,
    answerSdp
  };
};

// handlers/Chrome111.js, receive(), for one audio consumer; Transport.consume() first
// normalizes the parameters through ortc.canReceive()
const receiveOffer = (device: ReturnType<typeof loadDevice>, transport: TTransport, consumer: any) => {
  const remoteSdp = new RemoteSdp(clone(transport));
  const rtpParameters = clone(consumer.rtpParameters);
  const canReceive = ortc.canReceive(rtpParameters, device.recvRtpCapabilities);
  const localId = rtpParameters.mid ?? '0';
  const { msidStreamId } = ortcUtils.getMsidStreamIdAndTrackId(rtpParameters.msid);

  remoteSdp.receive({
    mid: localId,
    kind: 'audio',
    offerRtpParameters: rtpParameters,
    streamId: msidStreamId ?? rtpParameters.rtcp?.cname ?? '-',
    trackId: consumer.id
  });

  return { remoteSdp, rtpParameters, localId, canReceive, offerSdp: remoteSdp.getSdp() };
};

const receiveAnswer = (
  transport: TTransport,
  received: ReturnType<typeof receiveOffer>,
  answer: string
) => {
  const localSdpObject = sdpTransform.parse(answer);
  const answerMediaObject = localSdpObject.media.find((m: any) => String(m.mid) === received.localId);

  commonUtils.applyCodecParameters({
    offerRtpParameters: received.rtpParameters,
    answerMediaObject
  });

  const answerSdp = sdpTransform.write(localSdpObject);
  const forcedLocalDtlsRole =
    transport.dtlsParameters.role && transport.dtlsParameters.role !== 'auto'
      ? transport.dtlsParameters.role === 'server' ? 'client' : 'server'
      : undefined;
  const dtlsParameters = commonUtils.extractDtlsParameters({ sdpObject: localSdpObject });

  dtlsParameters.role = forcedLocalDtlsRole ?? 'client';

  return { answerSdp, dtlsParameters };
};

// the server side, made with a real mediasoup worker so the transports and the consumer's
// parameters are exactly what the Accordance server would send
const makeServerSide = async (captured: any) => {
  const worker = await mediasoup.createWorker({ logLevel: 'warn' });

  try {
    const router = await worker.createRouter({ mediaCodecs });
    const transportOptions = { listenInfos: [{ protocol: 'udp', ip: '127.0.0.1' }] };
    const toParams = (t: any): TTransport => ({
      id: t.id,
      iceParameters: t.iceParameters,
      iceCandidates: t.iceCandidates,
      dtlsParameters: t.dtlsParameters
    });

    const producerTransport = await router.createWebRtcTransport(transportOptions);
    const consumerTransport = await router.createWebRtcTransport(transportOptions);
    const routerRtpCapabilities = router.rtpCapabilities;

    const device = loadDevice(routerRtpCapabilities, captured.recvProbe, captured.sendProbe);
    const sent = send(device, toParams(producerTransport), captured);
    const producer = await producerTransport.produce({ kind: 'audio', rtpParameters: sent.rtpParameters });
    const consumer = await consumerTransport.consume({
      producerId: producer.id,
      rtpCapabilities: device.recvRtpCapabilities,
      paused: false
    });

    return {
      routerRtpCapabilities,
      producerTransport: toParams(producerTransport),
      consumerTransport: toParams(consumerTransport),
      consumer: {
        id: consumer.id,
        producerId: producer.id,
        kind: consumer.kind,
        type: consumer.type,
        rtpParameters: consumer.rtpParameters
      }
    };
  } finally {
    worker.close();
  }
};

const captured = await readInput('send');

if (!captured) {
  console.error(`missing inputs/${engine}-send.json, capture it with tools/sdp-capture first`);
  process.exit(1);
}

let server = await readInput('server');

if (!server) {
  server = await makeServerSide(captured);
  await writeInput('server', server);
  console.log(`made inputs/${engine}-server.json with a real mediasoup worker`);
}

const device = loadDevice(server.routerRtpCapabilities, captured.recvProbe, captured.sendProbe);
const sent = send(device, server.producerTransport, captured);
const received = receiveOffer(device, server.consumerTransport, server.consumer);

await writeInput('recv-offer', { offerSdp: received.offerSdp });

const recvAnswer = await readInput('recv-answer');

if (!recvAnswer) {
  console.log(`wrote inputs/${engine}-recv-offer.json; answer it on the capture page, then run again`);
  process.exit(0);
}

const answered = receiveAnswer(server.consumerTransport, received, recvAnswer.answerSdp);

const fixture = {
  generatedBy: `tools/fixtures/generate.ts with mediasoup-client ${mediasoupClientVersion}`,
  engine,
  userAgent: captured.userAgent,
  codecOptions,
  inputs: {
    routerRtpCapabilities: server.routerRtpCapabilities,
    producerTransport: server.producerTransport,
    consumerTransport: server.consumerTransport,
    consumer: server.consumer,
    recvProbe: captured.recvProbe,
    sendProbe: captured.sendProbe,
    sendOffer: captured.sendOffer,
    sendLocal: captured.sendLocal,
    streamId: captured.streamId,
    trackId: captured.trackId,
    mid: captured.mid,
    recvAnswer: recvAnswer.answerSdp
  },
  expected: {
    normalizedRouterRtpCapabilities: device.router,
    nativeRecvRtpCapabilities: device.nativeRecvRtpCapabilities,
    nativeSendRtpCapabilities: device.nativeSendRtpCapabilities,
    recvRtpCapabilities: device.recvRtpCapabilities,
    sendRtpCapabilities: device.sendRtpCapabilities,
    canProduceAudio: device.canProduceAudio,
    send: sent,
    receive: {
      canReceive: received.canReceive,
      normalizedRtpParameters: received.rtpParameters,
      offerSdp: received.offerSdp,
      answerSdp: answered.answerSdp,
      dtlsParameters: answered.dtlsParameters
    }
  }
};

await Bun.write(join(here, `${engine}.json`), JSON.stringify(fixture, null, 2) + '\n');
console.log(`wrote tools/fixtures/${engine}.json`);
