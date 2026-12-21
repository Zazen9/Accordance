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
        if (processorOptions?.preview) {
            this.raw = new Float32Array(sampleRate * 5);
            this.processed = new Float32Array(sampleRate * 5);
            this.written = 0;
        }
        this.clipPending = false;
        this.port.onmessage = () => { this.clipPending = false; };
        this.index = 0;
        this.denoising = false;
        this.speechGate = processorOptions?.speechGate ?? false;
        this.compressor = processorOptions?.compressor ?? false;
        this.expander = processorOptions?.expander ?? false;
        this.envelope = 0;
        this.dynamicsGain = 1;
        this.attack = 1 - Math.exp(-1 / (0.004 * sampleRate));
        this.release = 1 - Math.exp(-1 / (0.12 * sampleRate));
        const module = processorOptions?.rnnoise;
        if (module && sampleRate === 48000) {
            try {
                this.rnnoise = new WebAssembly.Instance(module).exports;
                const address = this.rnnoise.frame_buffer();
                // Prime FFT state before the first real-time callback.
                this.rnnoise.denoise(1, 0);
                this.frames = new Float32Array(this.rnnoise.memory.buffer, address, 960);
            } catch {
                this.rnnoise = null;
            }
        }
        this.port.postMessage({ rnnoise: Boolean(this.rnnoise) });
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

        // Keep at most one notification in flight, independent of UI speed.
        if (!this.clipPending) {
            for (const sample of input) {
                if (Math.abs(sample) >= 0.9999) {
                    this.clipPending = true;
                    this.port.postMessage(true);
                    break;
                }
            }
        }

        const suppressNoise = parameters.denoise[0] > 0;
        if (this.rnnoise && (suppressNoise || this.speechGate)) {
            this.denoising = true;
            for (let i = 0; i < input.length; i++) {
                this.frames[this.index] = input[i] * 32768;
                output[i] = this.frames[480 + this.index] / 32768;
                if (++this.index === 480) {
                    this.rnnoise.denoise(suppressNoise ? 1 : 0, this.speechGate ? 1 : 0);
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

        // With the speech gate, both must open: quiet speech from across the room stays out.
        this.applyLevelGate(output, parameters.threshold[0]);

        if (this.compressor || this.expander) {
            for (let i = 0; i < output.length; i++) {
                const peak = Math.abs(output[i]);
                this.envelope += (peak - this.envelope)
                    * (peak > this.envelope ? this.attack : this.release);
                const expanding = this.expander && this.envelope < 0.004;
                let target = 1;
                if (this.compressor && this.envelope > 0.126) {
                    target = Math.pow(0.126 / this.envelope, 2 / 3);
                } else if (expanding) {
                    target = Math.max(0.251, Math.sqrt(this.envelope / 0.004));
                }
                this.dynamicsGain += (target - this.dynamicsGain)
                    * (expanding ? this.release : this.attack);
                output[i] *= this.compressor
                    ? Math.min(this.dynamicsGain, 0.98 / Math.max(peak, 0.98))
                    : this.dynamicsGain;
            }
        }

        // A preview never monitors the microphone or feeds a send track.
        if (this.raw) {
            for (let i = 0; i < input.length && this.written < this.raw.length; i++) {
                this.raw[this.written] = input[i];
                this.processed[this.written++] = output[i];
            }
            output.fill(0);
            if (this.written === this.raw.length) {
                this.port.postMessage([this.raw, this.processed],
                    [this.raw.buffer, this.processed.buffer]);
                return false;
            }
        }
        return true;
    }

    applyLevelGate(output, threshold) {
        if (threshold === 0) {
            this.gain = 0;
            this.hold = 0;
            return;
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
    }
}
registerProcessor("accordance-noise-gate", AccordanceNoiseGate);
`;

export function supportsNoiseGate() {
    return typeof AudioWorkletNode === "function";
}

let compiledDenoiser;

export async function prepareMicrophone(context, threshold, denoise, speechGate, compressor, expander, wasm, preview = false) {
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

    const createGate = (module) => new AudioWorkletNode(context, "accordance-noise-gate", {
        parameterData: { threshold, denoise },
        processorOptions: { rnnoise: module, speechGate, compressor, expander, preview },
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
    // The constructor runs on the render thread. Wait for its result before
    // choosing the getUserMedia suppression constraints.
    const active = await new Promise((resolve) => {
        const timer = setTimeout(() => resolve(null), 1000);
        gate.port.onmessage = ({ data }) => {
            clearTimeout(timer);
            resolve(data.rnnoise);
        };
    });
    if (active === null) {
        gate.port.close();
        throw new Error("Microphone processor did not start");
    }
    return [gate, active];
}

export function connectMicrophone(context, stream, gate) {
    const source = context.createMediaStreamSource(stream);
    const destination = context.createMediaStreamDestination();
    destination.channelCount = 1;
    source.connect(gate).connect(destination);
    const clip = { pending: false, port: gate.port };
    gate.port.onmessage = () => { clip.pending = true; };
    return [
        destination.stream.getAudioTracks()[0],
        gate.parameters.get("threshold"),
        gate.parameters.get("denoise"),
        clip,
    ];
}

export function takeMicrophoneClip(clip) {
    if (!clip.pending) return false;
    clip.pending = false;
    clip.port.postMessage(null);
    return true;
}

export function connectPlayback(context, source) {
    const gain = context.createGain();
    const destination = context.createMediaStreamDestination();
    source.connect(gain).connect(destination);
    return [destination.stream, gain];
}

export function closePreview(test) {
    test.closed = true;
    test.cancel?.();
    test.source?.stop();
    test.clips = null;
    test.stream?.getTracks().forEach(track => track.stop());
    test.context?.close().catch(() => {});
}

export async function recordPreview(test, device, threshold, denoise, speech, compressor, expander, wasm) {
    const context = test.context = new AudioContext({ sampleRate: 48000 });
    const resumed = context.resume();
    try {
        // Compile while the Rust slice is still valid.
        const prepared = prepareMicrophone(context, threshold, denoise, speech, compressor, expander, wasm, true);
        const [[gate, active]] = await Promise.all([prepared, resumed]);
        if (test.closed || (!active && (denoise || speech))) throw Error("Processor unavailable");
        const stream = await navigator.mediaDevices.getUserMedia({ audio: {
            deviceId: device ? { exact: device } : undefined,
            echoCancellation: false, autoGainControl: false, noiseSuppression: false,
        } });
        if (test.closed) {
            stream.getTracks().forEach(track => track.stop());
            return;
        }
        test.stream = stream;
        test.clips = await new Promise((resolve, reject) => {
            const timer = setTimeout(reject, 8000);
            test.cancel = () => { clearTimeout(timer); reject(); };
            gate.port.onmessage = ({ data }) => {
                if (Array.isArray(data)) {
                    clearTimeout(timer);
                    resolve(data);
                }
            };
            context.createMediaStreamSource(stream).connect(gate).connect(context.destination);
        });
    } finally {
        test.cancel?.();
        test.cancel = null;
        test.stream?.getTracks().forEach(track => track.stop());
        test.stream = null;
        if (!test.closed) await context.close();
        test.context = null;
    }
}

export async function playPreview(test, processed, device) {
    const context = test.context = new AudioContext({ sampleRate: 48000 });
    try {
        await context.resume();
        if (device) await context.setSinkId(device);
        if (test.closed) return;
        const clip = test.clips[Number(processed)];
        const source = test.source = context.createBufferSource();
        source.buffer = context.createBuffer(1, clip.length, 48000);
        source.buffer.copyToChannel(clip, 0);
        source.connect(context.destination);
        await new Promise(resolve => {
            test.cancel = resolve;
            source.onended = resolve;
            source.start();
        });
    } finally {
        test.source = test.cancel = null;
        if (!test.closed) await context.close();
        test.context = null;
    }
}
