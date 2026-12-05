// Runs on the Web Audio render thread, independently of the UI and its timers.
const processor = `
class AccordanceNoiseGate extends AudioWorkletProcessor {
    static get parameterDescriptors() {
        return [
            { name: "threshold", defaultValue: 0, minValue: 0, maxValue: 1, automationRate: "k-rate" },
            { name: "denoise", defaultValue: 0, minValue: 0, maxValue: 1, automationRate: "k-rate" },
        ];
    }

    constructor({ processorOptions }) {
        super();
        this.index = 0;
        this.denoising = false;
        const module = processorOptions?.rnnoise;
        if (module && sampleRate === 48000) {
            try {
                this.rnnoise = new WebAssembly.Instance(module).exports;
                const address = this.rnnoise.frame_buffer();
                // Prime FFT state before the first real-time callback.
                this.rnnoise.denoise();
                this.frames = new Float32Array(this.rnnoise.memory.buffer, address, 960);
            } catch {
                this.rnnoise = null;
            }
        }
    }

    gain = 0;
    hold = 0;

    process(inputs, outputs, parameters) {
        const input = inputs[0]?.[0];
        const output = outputs[0][0];
        if (!input) {
            output.fill(0);
            return true;
        }

        if (this.rnnoise && parameters.denoise[0] > 0) {
            this.denoising = true;
            for (let i = 0; i < input.length; i++) {
                this.frames[this.index] = input[i] * 32768;
                output[i] = this.frames[480 + this.index] / 32768;
                if (++this.index === 480) {
                    this.rnnoise.denoise();
                    this.index = 0;
                }
            }
        } else {
            if (this.denoising) {
                this.denoising = false;
                this.index = 0;
                this.frames.fill(0, 480);
            }
            output.set(input);
        }

        const threshold = parameters.threshold[0];
        if (threshold === 0) {
            this.gain = 0;
            this.hold = 0;
            return true;
        }

        let energy = 0;
        for (const sample of output) {
            energy += sample * sample;
        }

        // Hold for 150 ms through brief pauses in speech.
        if (energy / output.length >= threshold) {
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
            output[i] *= this.gain;
        }
        return true;
    }
}
registerProcessor("accordance-noise-gate", AccordanceNoiseGate);
`;

export function supportsNoiseGate() {
    return typeof AudioWorkletNode === "function";
}

let compiledDenoiser;

export async function gateMicrophone(context, stream, threshold, denoise, wasm) {
    let rnnoise;
    if (context.sampleRate === 48000) {
        compiledDenoiser ??= WebAssembly.compile(wasm).catch(() => undefined);
        rnnoise = await compiledDenoiser;
    }
    const url = URL.createObjectURL(new Blob([processor], { type: "text/javascript" }));
    try {
        await context.audioWorklet.addModule(url);
    } finally {
        URL.revokeObjectURL(url);
    }

    const source = context.createMediaStreamSource(stream);
    const createGate = (module) => new AudioWorkletNode(context, "accordance-noise-gate", {
        parameterData: { threshold, denoise },
        processorOptions: { rnnoise: module },
        channelCount: 1,
        channelCountMode: "explicit",
        outputChannelCount: [1],
    });
    let gate;
    try {
        gate = createGate(rnnoise);
    } catch (error) {
        if (!rnnoise) throw error;
        gate = createGate(undefined);
    }
    const destination = context.createMediaStreamDestination();
    destination.channelCount = 1;
    source.connect(gate).connect(destination);
    return [
        destination.stream.getAudioTracks()[0],
        gate.parameters.get("threshold"),
        gate.parameters.get("denoise"),
    ];
}

const playbackProcessor = `
class AccordancePlaybackDynamics extends AudioWorkletProcessor {
    constructor({ processorOptions }) {
        super();
        this.compressor = processorOptions.compressor;
        this.expander = processorOptions.expander;
        this.envelope = 0;
        this.gain = 1;
        this.attack = 1 - Math.exp(-1 / (0.004 * sampleRate));
        this.release = 1 - Math.exp(-1 / (0.12 * sampleRate));
    }

    process(inputs, outputs) {
        const input = inputs[0];
        const output = outputs[0];
        if (input.length === 0) {
            for (const channel of output) channel.fill(0);
            return true;
        }

        // Link both channels, so loud sounds do not shift the stereo balance.
        for (let i = 0; i < output[0].length; i++) {
            let peak = 0;
            for (const channel of input) peak = Math.max(peak, Math.abs(channel[i]));
            this.envelope += (peak - this.envelope)
                * (peak > this.envelope ? this.attack : this.release);

            let target = 1;
            // 3:1 above -18 dBFS, and 1.5:1 below -48 dBFS (up to 12 dB reduction).
            if (this.compressor && this.envelope > 0.126) {
                target = Math.pow(0.126 / this.envelope, 2 / 3);
            }
            if (this.expander && this.envelope < 0.004) {
                target = Math.max(0.251, Math.sqrt(this.envelope / 0.004));
            }
            const coefficient = this.envelope < 0.004 && this.expander
                ? this.release : this.attack;
            this.gain += (target - this.gain) * coefficient;
            const gain = this.compressor ? Math.min(this.gain, 0.98 / Math.max(peak, 0.98)) : this.gain;
            for (let ch = 0; ch < output.length; ch++) {
                output[ch][i] = input[Math.min(ch, input.length - 1)][i] * gain;
            }
        }
        return true;
    }
}
registerProcessor("accordance-playback-dynamics", AccordancePlaybackDynamics);
`;

export async function preparePlayback(context) {
    const url = URL.createObjectURL(new Blob([playbackProcessor], { type: "text/javascript" }));
    try {
        await context.audioWorklet.addModule(url);
    } finally {
        URL.revokeObjectURL(url);
    }
}

export function connectPlayback(context, source, compressor, expander) {
    const processor = compressor || expander
        ? new AudioWorkletNode(context, "accordance-playback-dynamics", {
            channelCount: 2,
            channelCountMode: "explicit",
            outputChannelCount: [2],
            processorOptions: { compressor, expander },
        })
        : null;
    const gain = context.createGain();
    const destination = context.createMediaStreamDestination();
    source.connect(gain);
    if (processor) {
        gain.connect(processor).connect(destination);
    } else {
        gain.connect(destination);
    }
    return [destination.stream, processor, gain];
}
