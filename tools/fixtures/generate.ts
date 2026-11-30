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
import { join } from 'path';
import {
  RemoteSdp,
  type TDevice,
  type TTransport,
  clone,
  commonUtils,
  getLocalRtpCapabilities,
  loadDevice,
  mediaCodecs,
  mediasoup,
  mediasoupClientVersion,
  ortc,
  readInput as readNamedInput,
  receiveAnswer,
  receiveOne,
  sdpTransform,
  toTransportParams,
  unifiedPlanUtils,
  writeInput as writeNamedInput
} from './replay';

const engine = process.argv[2];

if (!engine || !/^[a-z0-9-]+$/.test(engine)) {
  console.error('usage: bun tools/fixtures/generate.ts <engine>');
  process.exit(1);
}

const here = import.meta.dir;
const readInput = (name: string) => readNamedInput(`${engine}-${name}`);
const writeInput = (name: string, value: unknown) => writeNamedInput(`${engine}-${name}`, value);

// accordance/apps/client/src/components/voice-provider/index.tsx, the microphone producer
const codecOptions = {
  opusStereo: false,
  opusFec: true,
  opusDtx: false,
  opusMaxPlaybackRate: 48000,
  opusMaxAverageBitrate: 128000
};

// handlers/Chrome111.js, send(), for one audio track with no encodings and Accordance's
// codec options; then Transport.produce() normalizes the parameters before sending them
const send = (device: TDevice, transport: TTransport, captured: any) => {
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

// handlers/Chrome111.js, receive(), for one audio consumer in a fresh transport
const receiveOffer = (device: TDevice, transport: TTransport, consumer: any) =>
  receiveOne(device, new RemoteSdp(clone(transport)), consumer, 0);

// the server side, made with a real mediasoup worker so the transports and the consumer's
// parameters are exactly what the Accordance server would send
const makeServerSide = async (captured: any) => {
  const worker = await mediasoup.createWorker({ logLevel: 'warn' });

  try {
    const router = await worker.createRouter({ mediaCodecs });
    const transportOptions = { listenInfos: [{ protocol: 'udp', ip: '127.0.0.1' }] };
    const toParams = toTransportParams;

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
