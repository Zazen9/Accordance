// Runs on the Web Audio render thread, independently of the UI and its timers.
const processor = `
class AccordanceNoiseGate extends AudioWorkletProcessor {
    gain = 0;
    hold = 0;

    process(inputs, outputs) {
        const input = inputs[0][0];
        const output = outputs[0][0];
        if (!input) {
            output.fill(0);
            return true;
        }

        let energy = 0;
        for (const sample of input) {
            energy += sample * sample;
        }

        // Open at -48 dBFS and hold for 150 ms through brief pauses in speech.
        if (energy / input.length >= Math.pow(10, -48 / 10)) {
            this.hold = Math.ceil(sampleRate * 0.15);
        }

        const attack = 1 / (sampleRate * 0.005);
        const release = 1 / (sampleRate * 0.04);
        for (let i = 0; i < output.length; i++) {
            if (this.hold > 0) {
                this.hold--;
                this.gain = Math.min(1, this.gain + attack);
            } else {
                this.gain = Math.max(0, this.gain - release);
            }
            output[i] = input[i] * this.gain;
        }
        return true;
    }
}
registerProcessor("accordance-noise-gate", AccordanceNoiseGate);
`;

export function supportsNoiseGate() {
    return typeof AudioWorkletNode === "function";
}

export async function gateMicrophone(context, stream) {
    const url = URL.createObjectURL(new Blob([processor], { type: "text/javascript" }));
    try {
        await context.audioWorklet.addModule(url);
    } finally {
        URL.revokeObjectURL(url);
    }

    const source = context.createMediaStreamSource(stream);
    const gate = new AudioWorkletNode(context, "accordance-noise-gate", {
        channelCount: 1,
        channelCountMode: "explicit",
        outputChannelCount: [1],
    });
    const destination = context.createMediaStreamDestination();
    destination.channelCount = 1;
    source.connect(gate).connect(destination);
    return destination.stream.getAudioTracks()[0];
}
