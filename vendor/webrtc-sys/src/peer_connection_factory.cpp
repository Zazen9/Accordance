/*
 * Copyright 2025 LiveKit, Inc.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include "livekit/peer_connection_factory.h"

#include <chrono>
#include <cmath>
#include <thread>
#include "api/make_ref_counted.h"
#include <algorithm>
#include <array>
#include <memory>
#include <utility>
#include <vector>

#include "api/audio_codecs/builtin_audio_decoder_factory.h"
#include "api/audio_codecs/builtin_audio_encoder_factory.h"
#include "api/audio/builtin_audio_processing_builder.h"
#include "api/create_modular_peer_connection_factory.h"
#include "api/environment/environment_factory.h"
#include "api/field_trials_view.h"
#include "api/peer_connection_interface.h"
#include "api/rtc_error.h"
#include "api/enable_media.h"
#include "api/rtc_event_log/rtc_event_log_factory.h"
#include "api/task_queue/default_task_queue_factory.h"
#include "api/video_codecs/builtin_video_decoder_factory.h"
#include "api/video_codecs/builtin_video_encoder_factory.h"
#include "api/audio/audio_device.h"
#include "api/audio_options.h"
#include "livekit/adm_proxy.h"
#include "livekit/audio_track.h"
#include "livekit/peer_connection.h"
#include "livekit/rtc_error.h"
#include "livekit/rtp_parameters.h"
#include "livekit/video_decoder_factory.h"
#include "livekit/video_encoder_factory.h"
#include "livekit/webrtc.h"
#include "common_audio/resampler/push_sinc_resampler.h"
#include "modules/audio_processing/audio_buffer.h"
#include "rtc_base/thread.h"
#include "webrtc-sys/src/peer_connection.rs.h"
#include "webrtc-sys/src/peer_connection_factory.rs.h"

namespace livekit_ffi {
namespace {

// WebRTC runs this on its capture thread after echo and noise processing.
// Accordance: the denoiser (RNNoise, in Rust) runs first when enabled, so the
// level and the gate see the cleaned signal. Adapt lower native capture
// rates to RNNoise's 48 kHz without changing the rate sent to the encoder.
class MicrophoneNoiseGate final : public webrtc::CustomProcessing {
 public:
  MicrophoneNoiseGate(std::shared_ptr<MicrophoneGateState> state,
                      std::shared_ptr<rust::Box<MicrophoneDenoiser>> denoiser,
                      bool speech_gate)
      : state_(std::move(state)), denoiser_(std::move(denoiser)),
        speech_gate_(speech_gate) {}

  void Initialize(int sample_rate_hz, int num_channels) override {
    sample_rate_hz_ = sample_rate_hz;
    hold_frames_ = sample_rate_hz * 150 / 1000;
    attack_step_ = 1000.0f / (sample_rate_hz * 5);
    release_step_ = 1000.0f / (sample_rate_hz * 40);
    remaining_hold_ = 0;
    gain_ = 0.0f;
    for (size_t channel = 0; channel < resamplers_.size(); ++channel) {
      auto& pair = resamplers_[channel];
      pair = {};
      if (channel < static_cast<size_t>(num_channels) &&
          (sample_rate_hz == 8000 || sample_rate_hz == 16000 ||
           sample_rate_hz == 32000)) {
        pair.up = std::make_unique<webrtc::PushSincResampler>(sample_rate_hz / 100, 480);
        pair.down = std::make_unique<webrtc::PushSincResampler>(480, sample_rate_hz / 100);
      }
    }
  }

  void Process(webrtc::AudioBuffer* audio) override {
    const size_t frames = audio->num_frames();
    const size_t channels = audio->num_channels();
    auto samples = audio->channels();

    const bool denoise = state_->denoise.load(std::memory_order_relaxed);
    if (denoiser_ && sample_rate_hz_ > 0 && (denoise || speech_gate_)) {
      for (size_t channel = 0; channel < channels; ++channel) {
        if (channel < resamplers_.size() &&
            resamplers_[channel].up && frames == static_cast<size_t>(sample_rate_hz_ / 100)) {
          auto& pair = resamplers_[channel];
          pair.up->Resample(samples[channel], frames, frame_.data(), frame_.size());
          (*denoiser_)->process_denoise(channel, 48000, denoise,
                                rust::Slice<float>(frame_.data(), frame_.size()));
          pair.down->Resample(frame_.data(), frame_.size(), samples[channel], frames);
        } else {
          (*denoiser_)->process_denoise(channel, static_cast<uint32_t>(sample_rate_hz_),
                                        denoise, rust::Slice<float>(samples[channel], frames));
        }
      }
    }

    float energy = 0.0f;
    for (size_t channel = 0; channel < channels; ++channel) {
      for (size_t frame = 0; frame < frames; ++frame) {
        const float sample = samples[channel][frame];
        energy += sample * sample;
      }
    }

    if (frames == 0 || channels == 0) {
      return;
    }
    const float power = energy / (32768.0f * 32768.0f * frames * channels);
    state_->input_power.store(power, std::memory_order_relaxed);
    const float threshold = state_->threshold_power.load(std::memory_order_relaxed);
    if (threshold == 0.0f) {
      remaining_hold_ = 0;
      gain_ = 0.0f;
    } else {
      if (power >= threshold) {
        remaining_hold_ = hold_frames_;
      }

      for (size_t frame = 0; frame < frames; ++frame) {
        if (remaining_hold_ > 0) {
          --remaining_hold_;
          gain_ = std::min(1.0f, gain_ + attack_step_);
        } else {
          gain_ = std::max(0.0f, gain_ - release_step_);
        }
        for (size_t channel = 0; channel < channels; ++channel) {
          samples[channel][frame] *= gain_;
        }
      }
    }

    if (denoiser_ && sample_rate_hz_ > 0) {
      for (size_t channel = 0; channel < channels; ++channel) {
        (*denoiser_)->process_dynamics(channel, static_cast<uint32_t>(sample_rate_hz_), rust::Slice<float>(samples[channel], frames));
      }
    }
  }

  std::string ToString() const override { return "MicrophoneNoiseGate"; }

 private:
  std::shared_ptr<MicrophoneGateState> state_;
  std::shared_ptr<rust::Box<MicrophoneDenoiser>> denoiser_;
  const bool speech_gate_;
  struct Resamplers {
    std::unique_ptr<webrtc::PushSincResampler> up;
    std::unique_ptr<webrtc::PushSincResampler> down;
  };
  std::array<Resamplers, 2> resamplers_;
  std::array<float, 480> frame_{};
  int sample_rate_hz_ = 0;
  int hold_frames_ = 0;
  int remaining_hold_ = 0;
  float attack_step_ = 0.0f;
  float release_step_ = 0.0f;
  float gain_ = 0.0f;
};

constexpr char kForcePlayoutDelayFieldTrial[] =
    "WebRTC-ForcePlayoutDelay/min_ms:0,max_ms:0/";
constexpr char kForcePlayoutDelayValue[] = "min_ms:0,max_ms:0";

class ZeroPlayoutDelayFieldTrials final : public webrtc::FieldTrialsView {
 public:
  std::string Lookup(absl::string_view key) const override {
    return key == "WebRTC-ForcePlayoutDelay" ? kForcePlayoutDelayValue : "";
  }

  std::unique_ptr<webrtc::FieldTrialsView> CreateCopy() const override {
    return std::make_unique<ZeroPlayoutDelayFieldTrials>();
  }
};

// Enables SPED (DTLS-in-STUN) via the WebRTC-IceHandshakeDtls field trial.
// SNAP (SCTP-INIT-in-SDP) is intentionally NOT set here: it maps to the
// immutable enable_sctp_snap RTCConfiguration field, so it must be carried on
// the RtcConfiguration (see RtcConfiguration.enable_sctp_snap) to stay
// consistent across create + set_configuration. Enabling it via a field trial
// makes set_configuration fail ("Modifying the configuration in an unsupported
// way").
class EnableWarpFieldTrials final : public webrtc::FieldTrialsView {
 public:
  std::string Lookup(absl::string_view key) const override {
    if (key == "WebRTC-IceHandshakeDtls") {
      return "Enabled";
    }
    return "";
  }

  std::unique_ptr<webrtc::FieldTrialsView> CreateCopy() const override {
    return std::make_unique<EnableWarpFieldTrials>();
  }
};

// Accordance: keep the whole microphone chain running while muted. By default WebRTC stops
// removing echo one frame before the mute's fade-out, so muting sends a short burst of echo.
class KeepProcessingWhileMutedFieldTrials final : public webrtc::FieldTrialsView {
 public:
  std::string Lookup(absl::string_view key) const override {
    return key == "WebRTC-MutedStateKillSwitch" ? "Enabled" : "";
  }

  std::unique_ptr<webrtc::FieldTrialsView> CreateCopy() const override {
    return std::make_unique<KeepProcessingWhileMutedFieldTrials>();
  }
};

// An Environment accepts a single FieldTrialsView, so to enable several
// independent trial groups (e.g. zero-playout-delay AND WARP) we combine their
// views into one: Lookup delegates to each sub-view and returns the first
// non-empty result. The groups' keys are disjoint, so ordering is irrelevant.
class CompositeFieldTrials final : public webrtc::FieldTrialsView {
 public:
  explicit CompositeFieldTrials(
      std::vector<std::unique_ptr<webrtc::FieldTrialsView>> views)
      : views_(std::move(views)) {}

  std::string Lookup(absl::string_view key) const override {
    for (const auto& view : views_) {
      std::string value = view->Lookup(key);
      if (!value.empty()) {
        return value;
      }
    }
    return "";
  }

  std::unique_ptr<webrtc::FieldTrialsView> CreateCopy() const override {
    std::vector<std::unique_ptr<webrtc::FieldTrialsView>> copies;
    copies.reserve(views_.size());
    for (const auto& view : views_) {
      copies.push_back(view->CreateCopy());
    }
    return std::make_unique<CompositeFieldTrials>(std::move(copies));
  }

 private:
  std::vector<std::unique_ptr<webrtc::FieldTrialsView>> views_;
};

// zero_playout_delay and enable_warp are independent and may both be enabled;
// their field-trial views are composed into one.
webrtc::Environment CreateEnvironment(bool zero_playout_delay,
                                      bool enable_warp) {
  std::vector<std::unique_ptr<webrtc::FieldTrialsView>> views;
  views.push_back(std::make_unique<KeepProcessingWhileMutedFieldTrials>());
  if (zero_playout_delay) {
    views.push_back(std::make_unique<ZeroPlayoutDelayFieldTrials>());
  }
  if (enable_warp) {
    views.push_back(std::make_unique<EnableWarpFieldTrials>());
  }

  return webrtc::CreateEnvironment(
      std::make_unique<CompositeFieldTrials>(std::move(views)));
}

}  // namespace

class PeerConnectionObserver;

PeerConnectionFactory::PeerConnectionFactory(
    std::shared_ptr<RtcRuntime> rtc_runtime)
    : PeerConnectionFactory(std::move(rtc_runtime), false, false) {}

PeerConnectionFactory::PeerConnectionFactory(
    std::shared_ptr<RtcRuntime> rtc_runtime,
    bool zero_playout_delay)
    : PeerConnectionFactory(std::move(rtc_runtime), zero_playout_delay, false) {}

PeerConnectionFactory::PeerConnectionFactory(
    std::shared_ptr<RtcRuntime> rtc_runtime,
    bool zero_playout_delay,
    bool enable_warp,
    MicrophoneProcessing microphone)
    : rtc_runtime_(rtc_runtime),
      env_(CreateEnvironment(zero_playout_delay, enable_warp)),
      microphone_(microphone) {
  webrtc::PeerConnectionFactoryDependencies dependencies;
  dependencies.network_thread = rtc_runtime_->network_thread();
  dependencies.worker_thread = rtc_runtime_->worker_thread();
  dependencies.signaling_thread = rtc_runtime_->signaling_thread();
  dependencies.socket_factory = rtc_runtime_->network_thread()->socketserver();
  dependencies.event_log_factory = std::make_unique<webrtc::RtcEventLogFactory>();
  dependencies.env = env_;

  if (zero_playout_delay) {
    RTC_LOG(LS_INFO) << "WebRTC zero playout delay enabled with field trial: "
                     << kForcePlayoutDelayFieldTrial;
  }

  if (enable_warp) {
    RTC_LOG(LS_INFO) << "WebRTC WARP: SPED enabled via field trial "
                        "WebRTC-IceHandshakeDtls/Enabled/ (SNAP via "
                        "RtcConfiguration.enable_sctp_snap)";
  }

  // Create AdmProxy - it creates and initializes Platform ADM internally
  adm_proxy_ = rtc_runtime_->worker_thread()->BlockingCall([&] {
    return webrtc::make_ref_counted<livekit_ffi::AdmProxy>(
        env_, rtc_runtime_->worker_thread());
  });
  audio_device_ =
      std::make_shared<AudioDeviceController>(rtc_runtime_, adm_proxy_);

  dependencies.adm = adm_proxy_;
  dependencies.audio_mixer = adm_proxy_->audio_mixer();

  auto video_encoder_factory =
      std::make_unique<livekit_ffi::VideoEncoderFactory>();
  video_encoder_factory_ = video_encoder_factory.get();
  dependencies.video_encoder_factory = std::move(video_encoder_factory);
  dependencies.video_decoder_factory =
      std::move(std::make_unique<livekit_ffi::VideoDecoderFactory>());
  dependencies.audio_encoder_factory = webrtc::CreateBuiltinAudioEncoderFactory();
  dependencies.audio_decoder_factory = webrtc::CreateBuiltinAudioDecoderFactory();
  auto audio_processing = std::make_unique<webrtc::BuiltinAudioProcessingBuilder>();
  // Accordance: the default 5 filters find the speaker sound up to about 0.5 s later in
  // the microphone, and nothing is cancelled past that. 11 reach 1 s, for wireless speakers.
  webrtc::EchoCanceller3Config echo;
  auto multichannel_echo =
      webrtc::EchoCanceller3Config::CreateDefaultMultichannelConfig();
  echo.delay.num_filters = 11;
  multichannel_echo.delay.num_filters = 11;
  audio_processing->SetEchoCancellerConfig(echo, multichannel_echo);
  if (microphone_.meter) {
    microphone_gate_ = std::make_shared<MicrophoneGateState>();
    audio_processing->SetCapturePostProcessing(
        std::make_unique<MicrophoneNoiseGate>(microphone_gate_,
                                              microphone_.denoiser,
                                              microphone_.speech_gate));
  }
  dependencies.audio_processing_builder = std::move(audio_processing);

  webrtc::EnableMedia(dependencies);
  peer_factory_ =
      webrtc::CreateModularPeerConnectionFactory(std::move(dependencies));

  if (peer_factory_.get() == nullptr) {
    RTC_LOG_ERR(LS_ERROR) << "Failed to create PeerConnectionFactory";
    return;
  }
}

PeerConnectionFactory::~PeerConnectionFactory() {
  RTC_LOG(LS_VERBOSE) << "PeerConnectionFactory::~PeerConnectionFactory()";

  peer_factory_ = nullptr;
  audio_device_ = nullptr;
  rtc_runtime_->worker_thread()->BlockingCall(
      [this] { adm_proxy_ = nullptr; });
}

std::shared_ptr<PeerConnection> PeerConnectionFactory::create_peer_connection(
    RtcConfiguration config,
    rust::Box<PeerConnectionObserverWrapper> observer) const {
  std::shared_ptr<PeerConnection> pc = std::make_shared<PeerConnection>(
      rtc_runtime_, peer_factory_, std::move(observer));

  if (!pc->Initialize(to_native_rtc_configuration(config))) {
    throw BridgeException(serialize_error(to_error(webrtc::RTCError(
        webrtc::RTCErrorType::INTERNAL_ERROR, "failed to initialize pc"))));
  }

  return pc;
}

std::shared_ptr<VideoTrack> PeerConnectionFactory::create_video_track(
    rust::String label,
    std::shared_ptr<VideoTrackSource> source) const {
  return std::static_pointer_cast<VideoTrack>(
      rtc_runtime_->get_or_create_media_stream_track(
          peer_factory_->CreateVideoTrack(source->get(), label.c_str())));
}

std::shared_ptr<AudioTrack> PeerConnectionFactory::create_audio_track(
    rust::String label,
    std::shared_ptr<AudioTrackSource> source) const {
  return std::static_pointer_cast<AudioTrack>(
      rtc_runtime_->get_or_create_media_stream_track(
          peer_factory_->CreateAudioTrack(label.c_str(), source->get().get())));
}

std::shared_ptr<AudioTrack> PeerConnectionFactory::create_device_audio_track(
    rust::String label) const {
  // Create an audio source that uses the ADM for capture
  webrtc::AudioOptions audio_options;
  audio_options.echo_cancellation = microphone_.echo_cancellation;
  // Automatic mode would let Windows' built-in canceller replace WebRTC's own and
  // capture at 16 kHz. Linux only has WebRTC's.
  audio_options.echo_cancellation_mode = webrtc::AudioProcessingMode::kSoftware;
  audio_options.auto_gain_control = microphone_.auto_gain_control;
  audio_options.noise_suppression = microphone_.noise_suppression;

  webrtc::scoped_refptr<webrtc::AudioSourceInterface> audio_source =
      peer_factory_->CreateAudioSource(audio_options);

  if (!audio_source) {
    RTC_LOG(LS_ERROR) << "Failed to create device audio source";
    return nullptr;
  }

  return std::static_pointer_cast<AudioTrack>(
      rtc_runtime_->get_or_create_media_stream_track(
          peer_factory_->CreateAudioTrack(label.c_str(), audio_source.get())));
}

RtpCapabilities PeerConnectionFactory::rtp_sender_capabilities(
    MediaType type) const {
  return to_rust_rtp_capabilities(peer_factory_->GetRtpSenderCapabilities(
      static_cast<webrtc::MediaType>(type)));
}

RtpCapabilities PeerConnectionFactory::rtp_receiver_capabilities(
    MediaType type) const {
  return to_rust_rtp_capabilities(peer_factory_->GetRtpReceiverCapabilities(
      static_cast<webrtc::MediaType>(type)));
}

rust::Vec<rust::String> PeerConnectionFactory::video_encoder_backend_codecs(
    VideoEncoderBackend backend) const {
  rust::Vec<rust::String> codecs;
  if (!peer_factory_) {
    return codecs;
  }
  for (const auto& codec : video_encoder_factory_->BackendCodecs(backend)) {
    codecs.push_back(codec);
  }
  return codecs;
}

std::shared_ptr<AudioDeviceController> PeerConnectionFactory::audio_device() const {
  return audio_device_;
}

bool PeerConnectionFactory::zero_playout_delay_enabled() const {
  return env_.field_trials().Lookup("WebRTC-ForcePlayoutDelay") ==
         kForcePlayoutDelayValue;
}

// A private test owns its own device module. It never creates a call track,
// supplies a peer connection or replaces a live call's audio transport.
namespace {
class PreviewTransport final : public webrtc::AudioTransport {
 public:
  PreviewTransport(rust::Slice<float> pcm, bool play) : pcm_(pcm), play_(play) {}

  int32_t RecordedDataIsAvailable(const void* data, size_t frames, size_t bytes,
                                  size_t channels, uint32_t rate, uint32_t,
                                  int32_t, uint32_t level, bool,
                                  uint32_t& new_level) override {
    new_level = level;
    if (play_ || !Valid(data, frames, bytes, channels, rate)) return -1;
    const auto* samples = static_cast<const int16_t*>(data);
    const size_t start = cursor_.load(std::memory_order_relaxed);
    // The ADM supplies 10 ms blocks. Convert the device's rate to 48 kHz mono.
    auto mono = [&](size_t i) {
      return channels == 1 ? float(samples[i])
                           : (samples[2*i] + samples[2*i+1]) * 0.5f;
    };
    const size_t count = std::min<size_t>(480, pcm_.size() - start);
    for (size_t i = 0; i < count; ++i) {
      const size_t pos = i * frames;
      const size_t j = pos / 480;
      const float a = mono(j);
      pcm_[start + i] = a + (mono(std::min(j+1, frames-1)) - a) * (pos % 480) / 480.f;
    }
    cursor_.store(start + count, std::memory_order_release);
    return 0;
  }

  int32_t RecordedDataIsAvailable(const void* data, size_t frames, size_t bytes,
                                  size_t channels, uint32_t rate, uint32_t delay,
                                  int32_t drift, uint32_t level, bool key,
                                  uint32_t& new_level, std::optional<int64_t>) override {
    return RecordedDataIsAvailable(data, frames, bytes, channels, rate, delay,
                                   drift, level, key, new_level);
  }

  int32_t NeedMorePlayData(size_t frames, size_t bytes, size_t channels,
                           uint32_t rate, void* data, size_t& written,
                           int64_t* elapsed, int64_t* ntp) override {
    written = 0;
    if (!play_ || !Valid(data, frames, bytes, channels, rate)) return -1;
    auto* dest = static_cast<int16_t*>(data);
    size_t start = cursor_.load(std::memory_order_relaxed);
    for (size_t i = 0; i < frames; ++i) {
      size_t j = start + i * 480 / frames;
      float sample = j < pcm_.size() ? pcm_[j] : 0.f;
      if (!std::isfinite(sample)) sample = 0.f;
      std::fill_n(dest + i * channels, channels,
                  static_cast<int16_t>(std::clamp(sample, -32768.f, 32767.f)));
    }
    written = frames;
    if (elapsed) *elapsed = -1;
    if (ntp) *ntp = -1;
    cursor_.store(std::min(start + 480, pcm_.size()), std::memory_order_release);
    return 0;
  }
  void PullRenderData(int, int, size_t, size_t, void*, int64_t*, int64_t*) override {}
  size_t position() const { return cursor_.load(std::memory_order_acquire); }

 private:
  bool Valid(const void* data, size_t frames, size_t bytes, size_t channels, uint32_t rate) {
    return data && frames && frames <= 1920 && rate == frames * 100 &&
           (channels == 1 || channels == 2) && (bytes == 2 || bytes == 2 * channels);
  }
  rust::Slice<float> pcm_;
  bool play_;
  std::atomic<size_t> cursor_{0};
};
}  // namespace

size_t private_audio(rust::String device, rust::Slice<float> samples,
                     bool play, const PreviewStop& stop) {
  const size_t limit = 240000 + (play ? 3 * 480 : 0);  // Allow the processor tail.
  if (samples.empty() || samples.size() > limit || stop.stopped()) return 0;
  PreviewTransport transport(samples, play);
  auto runtime = RtcRuntime::create();
  auto* worker = runtime->worker_thread();
  auto adm = worker->BlockingCall([&] {
    return webrtc::make_ref_counted<AdmProxy>(CreateEnvironment(false, false), worker);
  });
  AudioDeviceController controller(runtime, adm);
  adm->RegisterAudioCallback(&transport);
  if (!controller.acquire_platform_adm()) return 0;
  controller.set_adm_playout_enabled(play);
  controller.set_adm_recording_enabled(!play);
  const bool selected = device.empty() ||
      (play ? controller.set_playout_device_by_guid(std::move(device))
            : controller.set_recording_device_by_guid(std::move(device)));
  const bool started = selected && !stop.stopped() &&
      (play ? controller.init_playout() && controller.start_playout()
            : controller.init_recording() && controller.start_recording());
  // Only this blocking task waits. Stop the ADM before Rust can use the buffer again.
  using namespace std::chrono;
  auto deadline = steady_clock::now() + seconds(6);
  while (started && !stop.stopped() && transport.position() < samples.size() &&
         steady_clock::now() < deadline) {
    std::this_thread::sleep_for(milliseconds(10));
  }
  if (play) controller.stop_playout();
  else controller.stop_recording();
  adm->RegisterAudioCallback(nullptr);
  controller.release_platform_adm();
  return transport.position();
}

std::shared_ptr<PeerConnectionFactory> create_peer_connection_factory() {
  return std::make_shared<PeerConnectionFactory>(RtcRuntime::create());
}

std::shared_ptr<PeerConnectionFactory>
create_peer_connection_factory_with_zero_playout_delay() {
  return std::make_shared<PeerConnectionFactory>(RtcRuntime::create(), true);
}

std::shared_ptr<PeerConnectionFactory>
create_peer_connection_factory_with_options(bool zero_playout_delay,
                                            bool enable_warp) {
  return std::make_shared<PeerConnectionFactory>(RtcRuntime::create(),
                                                 zero_playout_delay,
                                                 enable_warp);
}

void PeerConnectionFactory::set_microphone_gate(float power) const {
  if (microphone_gate_) {
    microphone_gate_->threshold_power.store(power, std::memory_order_relaxed);
  }
}

void PeerConnectionFactory::set_microphone_denoise(bool enabled) const {
  if (microphone_gate_) {
    microphone_gate_->denoise.store(enabled, std::memory_order_relaxed);
  }
}

float PeerConnectionFactory::microphone_input_power() const {
  return microphone_gate_ ? microphone_gate_->input_power.load(std::memory_order_relaxed)
                          : 0.0f;
}

bool PeerConnectionFactory::take_microphone_clip() const {
  return adm_proxy_ && adm_proxy_->take_microphone_clip();
}

std::shared_ptr<PeerConnectionFactory>
create_peer_connection_factory_with_microphone(
    bool echo_cancellation,
    bool noise_suppression,
    bool auto_gain_control,
    bool speech_gate,
    float gate_power,
    rust::Box<MicrophoneDenoiser> denoiser) {
  auto factory = std::make_shared<PeerConnectionFactory>(
      RtcRuntime::create(), false, false,
      MicrophoneProcessing{
          echo_cancellation, noise_suppression, auto_gain_control, true, speech_gate,
          std::make_shared<rust::Box<MicrophoneDenoiser>>(std::move(denoiser))});
  factory->set_microphone_gate(gate_power);
  return factory;
}

}  // namespace livekit_ffi
