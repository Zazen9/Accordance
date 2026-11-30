// Generates the video receive fixtures the mediasoup-signaling tests compare against: the
// real mediasoup-client 3.26 logic (and a real mediasoup worker for the server side) on
// probes captured from a real WebRTC engine.
//
//   bun tools/fixtures/generate-video.ts <engine>
//
// Inputs in tools/fixtures/inputs, named after <engine> (for example `chromium`):
//   <engine>-video-probes.json   the recv and send probes, audio and video transceivers as
//                                Chrome111.getNativeRtpCapabilities() makes them (captured)
//   <engine>-video-server.json   router capabilities, a consumer transport and one consumer
//                                per server video codec, made here once with a real worker
//                                and reused so the output stays stable
//   <engine>-video-offers.json   the receive offers, one per consumer in order on one
//                                transport, as Chrome111.receive() makes them (made here)
//   <engine>-video-answers.json  the engine's answer to each offer, in order, on one
//                                PeerConnection (captured)
//
// Video needs no codec parameter changes in the answer (applyCodecParameters only touches
// Opus), so the captured answers are what the PeerConnection set as its local description.
import { join } from 'path';
import {
  RemoteSdp,
  clone,
  loadDevice,
  mediaCodecs,
  mediasoup,
  mediasoupClientVersion,
  readInput as readNamedInput,
  receiveAnswer,
  receiveOne,
  toTransportParams,
  writeInput as writeNamedInput
} from './replay';

const engine = process.argv[2];

if (!engine || !/^[a-z0-9-]+$/.test(engine)) {
  console.error('usage: bun tools/fixtures/generate-video.ts <engine>');
  process.exit(1);
}

const here = import.meta.dir;
const readInput = (name: string) => readNamedInput(`${engine}-video-${name}`);
const writeInput = (name: string, value: unknown) => writeNamedInput(`${engine}-video-${name}`, value);

// what a browser announces for video, given to every producer
const videoFeedback = [
  { type: 'nack' },
  { type: 'nack', parameter: 'pli' },
  { type: 'ccm', parameter: 'fir' },
  { type: 'goog-remb' },
  { type: 'transport-cc' }
];

// one producer per server video codec, with the parameters a browser would send
const videoCodecs = mediaCodecs
  .filter((codec) => codec.kind === 'video')
  .map((codec) => {
    const { 'x-google-start-bitrate': _, ...parameters } = codec.parameters as Record<string, unknown>;

    return { mimeType: codec.mimeType, parameters };
  });

const makeServerSide = async (probes: any) => {
  const worker = await mediasoup.createWorker({ logLevel: 'warn' });

  try {
    const router = await worker.createRouter({ mediaCodecs });
    const transportOptions = { listenInfos: [{ protocol: 'udp', ip: '127.0.0.1' }] };
    const producerTransport = await router.createWebRtcTransport(transportOptions);
    const consumerTransport = await router.createWebRtcTransport(transportOptions);
    const routerRtpCapabilities = router.rtpCapabilities;
    const device = loadDevice(routerRtpCapabilities, probes.recvProbe, probes.sendProbe);
    const consumers = [];

    for (const [index, codec] of videoCodecs.entries()) {
      const payloadType = 100 + index * 2;
      const ssrc = 1_000_000 + index * 10;
      const producer = await producerTransport.produce({
        kind: 'video',
        rtpParameters: {
          mid: String(index),
          codecs: [
            {
              mimeType: codec.mimeType,
              payloadType,
              clockRate: 90000,
              parameters: codec.parameters,
              rtcpFeedback: videoFeedback
            },
            {
              mimeType: 'video/rtx',
              payloadType: payloadType + 1,
              clockRate: 90000,
              parameters: { apt: payloadType },
              rtcpFeedback: []
            }
          ],
          headerExtensions: [],
          encodings: [{ ssrc, rtx: { ssrc: ssrc + 1 } }],
          rtcp: { cname: `fixture-${index}` }
        }
      });
      const canConsume = router.canConsume({
        producerId: producer.id,
        rtpCapabilities: device.recvRtpCapabilities
      });

      if (!canConsume) {
        consumers.push({ codec, canConsume });
        continue;
      }

      const consumer = await consumerTransport.consume({
        producerId: producer.id,
        rtpCapabilities: device.recvRtpCapabilities,
        paused: false
      });

      consumers.push({
        codec,
        canConsume,
        consumer: {
          id: consumer.id,
          producerId: producer.id,
          kind: consumer.kind,
          type: consumer.type,
          rtpParameters: consumer.rtpParameters
        }
      });
    }

    return {
      routerRtpCapabilities,
      consumerTransport: toTransportParams(consumerTransport),
      consumers
    };
  } finally {
    worker.close();
  }
};

const probes = await readInput('probes');

if (!probes) {
  console.error(`missing inputs/${engine}-video-probes.json; capture the probes first`);
  process.exit(1);
}

let server = await readInput('server');

if (!server) {
  server = await makeServerSide(probes);
  await writeInput('server', server);
  console.log(`made inputs/${engine}-video-server.json with a real mediasoup worker`);
}

const device = loadDevice(server.routerRtpCapabilities, probes.recvProbe, probes.sendProbe);
const remoteSdp = new RemoteSdp(clone(server.consumerTransport));
const consumable = server.consumers.filter((entry: any) => entry.canConsume);
const receives = [];

for (const [index, entry] of consumable.entries()) {
  // setupTransport() on the first receive sets the remote DTLS role before the next offer
  if (index === 1) remoteSdp.updateDtlsRole('server');

  receives.push(receiveOne(device, remoteSdp, entry.consumer, index));
}

await writeInput('offers', { offers: receives.map((received) => received.offerSdp) });

const captured = await readInput('answers');

if (!captured || captured.answers.length !== receives.length) {
  console.log(
    `wrote inputs/${engine}-video-offers.json; answer the ${receives.length} offers in order, then run again`
  );
  process.exit(0);
}

const fixture = {
  generatedBy: `tools/fixtures/generate-video.ts with mediasoup-client ${mediasoupClientVersion}`,
  engine,
  userAgent: probes.userAgent,
  inputs: {
    routerRtpCapabilities: server.routerRtpCapabilities,
    consumerTransport: server.consumerTransport,
    consumers: server.consumers,
    recvProbe: probes.recvProbe,
    sendProbe: probes.sendProbe,
    answers: captured.answers
  },
  expected: {
    normalizedRouterRtpCapabilities: device.router,
    nativeRecvRtpCapabilities: device.nativeRecvRtpCapabilities,
    nativeSendRtpCapabilities: device.nativeSendRtpCapabilities,
    recvRtpCapabilities: device.recvRtpCapabilities,
    sendRtpCapabilities: device.sendRtpCapabilities,
    canProduceAudio: device.canProduceAudio,
    canProduceVideo: device.canProduceVideo,
    receives: receives.map((received, index) => {
      const answered = receiveAnswer(server.consumerTransport, received, captured.answers[index]);

      return {
        localId: received.localId,
        canReceive: received.canReceive,
        normalizedRtpParameters: received.rtpParameters,
        offerSdp: received.offerSdp,
        answerSdp: answered.answerSdp,
        dtlsParameters: answered.dtlsParameters
      };
    })
  }
};

await Bun.write(join(here, `${engine}-video.json`), JSON.stringify(fixture, null, 2) + '\n');
console.log(`wrote tools/fixtures/${engine}-video.json`);
