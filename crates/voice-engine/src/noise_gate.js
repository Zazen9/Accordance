// Runs on the Web Audio render thread, independently of the UI and its timers.
const processor = `
class AccordanceNoiseGate extends AudioWorkletProcessor {
    static get parameterDescriptors() {
        return [{ name: "threshold", defaultValue: 0, minValue: 0, maxValue: 1, automationRate: "k-rate" }];
    }

    gain = 0;
    hold = 0;

    process(inputs, outputs, parameters) {
        const input = inputs[0][0];
        const output = outputs[0][0];
        if (!input) {
            output.fill(0);
            return true;
        }

        const threshold = parameters.threshold[0];
        if (threshold === 0) {
            this.gain = 0;
            this.hold = 0;
            output.set(input);
            return true;
        }

        let energy = 0;
        for (const sample of input) {
            energy += sample * sample;
        }

        // Hold for 150 ms through brief pauses in speech.
        if (energy / input.length >= threshold) {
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

export async function gateMicrophone(context, stream, threshold) {
    const url = URL.createObjectURL(new Blob([processor], { type: "text/javascript" }));
    try {
        await context.audioWorklet.addModule(url);
    } finally {
        URL.revokeObjectURL(url);
    }

    const source = context.createMediaStreamSource(stream);
    const gate = new AudioWorkletNode(context, "accordance-noise-gate", {
        parameterData: { threshold },
        channelCount: 1,
        channelCountMode: "explicit",
        outputChannelCount: [1],
    });
    const destination = context.createMediaStreamDestination();
    destination.channelCount = 1;
    source.connect(gate).connect(destination);
    return [destination.stream.getAudioTracks()[0], gate.parameters.get("threshold")];
}
