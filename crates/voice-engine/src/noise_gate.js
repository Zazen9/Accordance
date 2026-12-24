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
                const address = this.rnnoise.frame_buffer(this.speechGate ? 1 : 0);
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

function compileDenoiser(wasm) {
    return compiledDenoiser ??= WebAssembly.compile(wasm).catch(() => undefined);
}

export async function prepareMicrophone(context, threshold, denoise, speechGate, compressor, expander, wasm) {
    let rnnoise;
    if (context.sampleRate === 48000) {
        rnnoise = await compileDenoiser(wasm);
    }
    const url = URL.createObjectURL(new Blob([processor], { type: "text/javascript" }));
    try {
        await context.audioWorklet.addModule(url);
    } finally {
        URL.revokeObjectURL(url);
    }

    const createGate = (module) => new AudioWorkletNode(context, "accordance-noise-gate", {
        parameterData: { threshold, denoise },
        processorOptions: { rnnoise: module, speechGate, compressor, expander },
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

// A private recording has one fixed buffer and no connection to any call.
// The worklet writes silence to its output and transfers the clip only once.
const recorder = `
class LocalRecorder extends AudioWorkletProcessor {
    constructor() {
        super();
        this.samples = new Float32Array(5 * sampleRate);
        this.count = 0;
        this.port.onmessage = () => this.finish();
    }
    finish() {
        if (!this.samples) return;
        const data = this.samples;
        this.samples = null;
        this.port.postMessage({ data, count: this.count }, [data.buffer]);
    }
    process(inputs) {
        if (!this.samples) return false;
        const input = inputs[0][0];
        if (input) {
            for (let i = 0; i < input.length && this.count < this.samples.length; i++) {
                this.samples[this.count++] = input[i];
            }
            if (this.count === this.samples.length) this.finish();
        }
        return Boolean(this.samples);
    }
}
registerProcessor('accordance-recorder', LocalRecorder);
`;

export function stopPreview(job) {
    job.stopped = true;
    job.end?.();
}

export async function recordPreview(job, device) {
    if (job.stopped) throw new Error('cancelled');
    const context = new AudioContext({ sampleRate: 48000 });
    let stream, node, timer;
    const release = () => {
        stream?.getTracks().forEach(track => track.stop());
        node?.disconnect();
        if (context.state !== 'closed') context.close().catch(() => {});
    };
    job.end = release;
    try {
        await context.resume();
        if (context.sampleRate !== 48000) throw new Error('unsupported sample rate');
        if (job.stopped) throw new Error('cancelled');
        const audio = { echoCancellation: false, autoGainControl: false, noiseSuppression: false, channelCount: 1 };
        if (device) audio.deviceId = { exact: device };
        // Stop cannot dismiss a permission prompt. Finish the UI operation
        // immediately and close any tracks that arrive after cancellation.
        stream = await new Promise((resolve, reject) => {
            job.end = () => reject(new Error('cancelled'));
            navigator.mediaDevices.getUserMedia({ audio }).then(result => {
                if (job.stopped) result.getTracks().forEach(track => track.stop());
                else resolve(result);
            }, reject);
        });
        job.end = release;
        if (job.stopped) throw new Error('cancelled');
        const url = URL.createObjectURL(new Blob([recorder], { type: 'text/javascript' }));
        try {
            await context.audioWorklet.addModule(url);
        } finally {
            URL.revokeObjectURL(url);
        }
        if (job.stopped) throw new Error('cancelled');
        node = new AudioWorkletNode(context, 'accordance-recorder', { channelCount: 1, channelCountMode: 'explicit' });
        return await new Promise((resolve, reject) => {
            node.port.onmessage = ({data: {data, count}}) => {
                if (count < 480) reject(new Error('empty'));
                else resolve(data.subarray(0, count));
            };
            node.onprocessorerror = reject;
            timer = setTimeout(() => reject(new Error('capture timeout')), 6000);
            job.end = () => {
                node.port.postMessage('stop');
                stream.getTracks().forEach(track => track.stop());
            };
            context.createMediaStreamSource(stream).connect(node).connect(context.destination);
        });
    } finally {
        clearTimeout(timer);
        node?.port.close();
        job.end = null;
        release();
    }
}

export async function playPreview(job, device, samples, threshold, denoise, speech, compressor, expander, wasm) {
    if (job.stopped) return;
    const context = new AudioContext({ sampleRate: 48000 });
    const processed = threshold || denoise || speech || compressor || expander;
    // Consume the borrowed WASM bytes before an await can let Rust grow memory.
    if (processed && context.sampleRate === 48000) compileDenoiser(wasm);
    let source, gate, timer;
    const release = () => {
        source?.disconnect();
        gate?.disconnect();
        if (context.state !== 'closed') context.close().catch(() => {});
    };
    job.end = release;
    try {
        await context.resume();
        if (device) await context.setSinkId(device);
        if (job.stopped) return;
        if (processed) {
            const [processor, ready] = await prepareMicrophone(context, threshold, denoise, speech, compressor, expander, wasm);
            gate = processor;
            if (!ready && (denoise || speech)) throw new Error('processing unavailable');
        }
        if (job.stopped) return;
        // Flush the worklet's final RNNoise and lookahead blocks with silence.
        const buffer = context.createBuffer(1, samples.length + (gate ? 1920 : 0), 48000);
        buffer.copyToChannel(samples, 0);
        source = context.createBufferSource();
        source.buffer = buffer;
        if (gate) source.connect(gate).connect(context.destination);
        else source.connect(context.destination);
        await new Promise((resolve, reject) => {
            timer = setTimeout(() => reject(new Error('playback timeout')), 6500);
            source.onended = resolve;
            job.end = () => { release(); resolve(); };
            source.start();
        });
    } finally {
        clearTimeout(timer);
        gate?.port.close();
        job.end = null;
        release();
    }
}
