// The parts of mediasoup-client 3.26 that the fixture generators replay, loaded from the
// Accordance checkout so the fixtures come from the exact library the React client uses,
// plus the server's router codecs. Shared by generate.ts (audio send and receive) and
// generate-video.ts (video receive).
import { createRequire } from 'module';
import { dirname, join, resolve } from 'path';

const here = import.meta.dir;
const accordance = resolve(here, '../../../accordance');

const serverRequire = createRequire(join(accordance, 'apps/server/package.json'));
const clientRequire = createRequire(join(accordance, 'apps/client/package.json'));
const mediasoupClientLib = dirname(clientRequire.resolve('mediasoup-client'));
const libRequire = createRequire(join(mediasoupClientLib, 'index.js'));

export const mediasoup = serverRequire('mediasoup');
export const ortc = libRequire('./ortc.js');
export const ortcUtils = libRequire('./handlers/ortc/utils.js');
export const commonUtils = libRequire('./handlers/sdp/commonUtils.js');
export const unifiedPlanUtils = libRequire('./handlers/sdp/unifiedPlanUtils.js');
export const { RemoteSdp } = libRequire('./handlers/sdp/RemoteSdp.js');
export const sdpTransform = libRequire('sdp-transform');
export const mediasoupClientVersion = libRequire('../package.json').version;

export const clone = <T>(value: T): T => (value === undefined ? value : structuredClone(value));

export const inputsDir = join(here, 'inputs');

export const readInput = async (name: string) => {
  const file = Bun.file(join(inputsDir, `${name}.json`));

  return (await file.exists()) ? file.json() : undefined;
};

export const writeInput = (name: string, value: unknown) =>
  Bun.write(join(inputsDir, `${name}.json`), JSON.stringify(value, null, 2) + '\n');

// accordance/apps/server/src/runtimes/voice.ts, defaultRouterOptions. Kept in step by hand;
// the fixtures record the capabilities it produced, so a drift shows up as a diff
export const mediaCodecs = [
  { kind: 'video', mimeType: 'video/VP9', clockRate: 90000, parameters: { 'profile-id': 0, 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/VP8', clockRate: 90000, parameters: { 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/H264', clockRate: 90000, parameters: { 'packetization-mode': 1, 'profile-level-id': '42e01f', 'level-asymmetry-allowed': 1, 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/H264', clockRate: 90000, parameters: { 'packetization-mode': 1, 'profile-level-id': '640032', 'level-asymmetry-allowed': 1, 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/H264', clockRate: 90000, parameters: { 'packetization-mode': 1, 'profile-level-id': '4d0032', 'level-asymmetry-allowed': 1, 'x-google-start-bitrate': 2000 } },
  { kind: 'video', mimeType: 'video/AV1', clockRate: 90000, parameters: { 'x-google-start-bitrate': 2000 } },
  { kind: 'audio', mimeType: 'audio/opus', clockRate: 48000, channels: 2, parameters: { useinbandfec: 1, usedtx: 1, stereo: 1, 'sprop-stereo': 1, maxplaybackrate: 48000, maxaveragebitrate: 128000 } }
];

export type TTransport = {
  id: string;
  iceParameters: unknown;
  iceCandidates: unknown;
  dtlsParameters: any;
};

export const toTransportParams = (t: any): TTransport => ({
  id: t.id,
  iceParameters: t.iceParameters,
  iceCandidates: t.iceCandidates,
  dtlsParameters: t.dtlsParameters
});

// handlers/Chrome111.js, getLocalRtpCapabilities()
export const getLocalRtpCapabilities = (sdpObject: unknown) => {
  const caps = commonUtils.extractRtpCapabilities({ sdpObject });

  ortc.validateAndNormalizeRtpCapabilities(caps);
  ortcUtils.addNackSupportForOpus(caps);

  return caps;
};

// Device.js, load()
export const loadDevice = (routerRtpCapabilities: unknown, recvProbe: string, sendProbe: string) => {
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
    canProduceVideo: ortc.canSend('video', sendRtpCapabilities),
    getSendExtendedRtpCapabilities: (native: unknown) =>
      clone(ortc.getExtendedRtpCapabilities(native, router, false))
  };
};

export type TDevice = ReturnType<typeof loadDevice>;

// handlers/Chrome111.js, receive(), for one consumer added to `remoteSdp`; Transport.consume()
// first normalizes the parameters through ortc.canReceive(). `localId` is the consumer's
// mid when it has one, else the number of consumers already received
export const receiveOne = (
  device: TDevice,
  remoteSdp: any,
  consumer: any,
  received: number
) => {
  const rtpParameters = clone(consumer.rtpParameters);
  const canReceive = ortc.canReceive(rtpParameters, device.recvRtpCapabilities);
  const localId = rtpParameters.mid ?? String(received);
  const { msidStreamId } = ortcUtils.getMsidStreamIdAndTrackId(rtpParameters.msid);

  remoteSdp.receive({
    mid: localId,
    kind: consumer.kind,
    offerRtpParameters: rtpParameters,
    streamId: msidStreamId ?? rtpParameters.rtcp?.cname ?? '-',
    trackId: consumer.id
  });

  return { rtpParameters, localId, canReceive, offerSdp: remoteSdp.getSdp() };
};

// the rest of receive(): codec parameters carried into the answer, and the DTLS parameters
// that setupTransport() sends to the server on the first receive
export const receiveAnswer = (
  transport: TTransport,
  received: { rtpParameters: unknown; localId: string },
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
