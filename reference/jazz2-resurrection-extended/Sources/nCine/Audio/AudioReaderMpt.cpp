#include "AudioReaderMpt.h"

#if defined(WITH_OPENMPT)

#if defined(DEATH_TARGET_WINDOWS) && !defined(CMAKE_BUILD) && !defined(WITH_OPENMPT_DYNAMIC)
#	if defined(_M_X64)
#		pragma comment(lib, "../Libs/Windows/x64/libopenmpt.lib")
#	elif defined(_M_IX86)
#		pragma comment(lib, "../Libs/Windows/x86/libopenmpt.lib")
#	else
#		error Unsupported architecture
#	endif
#endif

#if defined(WITH_OPENMPT_DYNAMIC) && (defined(DEATH_TARGET_UNIX) || defined(DEATH_TARGET_APPLE))
#	include <dlfcn.h>
#endif

#include <algorithm>
#include <cmath>
#include <cstring>

using namespace Death::IO;

namespace nCine
{
#if defined(WITH_OPENMPT_DYNAMIC)
	void* AudioReaderMpt::_openmptLib = nullptr;
	bool AudioReaderMpt::_openmptLibInitialized = false;
	AudioReaderMpt::openmpt_module_create2_t* AudioReaderMpt::_openmpt_module_create2 = nullptr;
	AudioReaderMpt::openmpt_module_destroy_t* AudioReaderMpt::_openmpt_module_destroy = nullptr;
	AudioReaderMpt::openmpt_module_read_interleaved_stereo_t* AudioReaderMpt::_openmpt_module_read_interleaved_stereo = nullptr;
	AudioReaderMpt::openmpt_module_set_position_seconds_t* AudioReaderMpt::_openmpt_module_set_position_seconds = nullptr;
	AudioReaderMpt::openmpt_module_set_repeat_count_t* AudioReaderMpt::_openmpt_module_set_repeat_count = nullptr;
	AudioReaderMpt::openmpt_module_get_current_order_t* AudioReaderMpt::_openmpt_module_get_current_order = nullptr;
	AudioReaderMpt::openmpt_module_get_current_row_t* AudioReaderMpt::_openmpt_module_get_current_row = nullptr;
	AudioReaderMpt::openmpt_module_get_current_speed_t* AudioReaderMpt::_openmpt_module_get_current_speed = nullptr;
	AudioReaderMpt::openmpt_module_get_current_tempo_t* AudioReaderMpt::_openmpt_module_get_current_tempo = nullptr;
	AudioReaderMpt::openmpt_module_set_position_order_row_t* AudioReaderMpt::_openmpt_module_set_position_order_row = nullptr;
	AudioReaderMpt::openmpt_module_get_num_channels_t* AudioReaderMpt::_openmpt_module_get_num_channels = nullptr;
	AudioReaderMpt::openmpt_module_ext_create_t* AudioReaderMpt::_openmpt_module_ext_create = nullptr;
	AudioReaderMpt::openmpt_module_ext_destroy_t* AudioReaderMpt::_openmpt_module_ext_destroy = nullptr;
	AudioReaderMpt::openmpt_module_ext_get_module_t* AudioReaderMpt::_openmpt_module_ext_get_module = nullptr;
	AudioReaderMpt::openmpt_module_ext_get_interface_t* AudioReaderMpt::_openmpt_module_ext_get_interface = nullptr;
	// (a function of the loaded library, and whether the library has it)
#	define MPT(name) _openmpt_##name
#	define MPT_HAS(name) (_openmpt_##name != nullptr)
#else
#	define MPT(name) openmpt_##name
#	define MPT_HAS(name) true
#endif

	// Spelled with the fixed-width type the declaration uses: where `std::int32_t` is `long int` (MIPS,
	// among others) a plain `int` parameter would be a different signature and match nothing
	AudioReaderMpt::AudioReaderMpt(std::unique_ptr<Stream> fileHandle, std::int32_t frequency)
		: _fileHandle(std::move(fileHandle)), _frequency(frequency), _module(nullptr), _moduleExt(nullptr), _interactive{}, _hasInteractive(false)
	{
		if (!_fileHandle->IsValid()) {
			return;
		}

#if defined(WITH_OPENMPT_DYNAMIC)
		if (!TryLoadLibrary()) {
			return;
		}
#endif
		openmpt_stream_callbacks stream_callbacks;
		stream_callbacks.read = stream_read_func;
		stream_callbacks.seek = stream_seek_func;
		stream_callbacks.tell = stream_tell_func;

		// Extended: through the "ext" module where the library has it, for JJ2+ scripts' speed, tempo and channel volumes
		// (it plays the same); a plain module otherwise
		std::int64_t start = _fileHandle->GetPosition();
		if (MPT_HAS(module_ext_create) && MPT_HAS(module_ext_destroy) && MPT_HAS(module_ext_get_module) && MPT_HAS(module_ext_get_interface)) {
			_moduleExt = MPT(module_ext_create)(stream_callbacks, this, InternalLog, nullptr, nullptr, nullptr, nullptr, nullptr, nullptr);
			if (_moduleExt != nullptr) {
				_module = MPT(module_ext_get_module)(_moduleExt);
				_hasInteractive = (MPT(module_ext_get_interface)(_moduleExt, LIBOPENMPT_EXT_C_INTERFACE_INTERACTIVE, &_interactive, sizeof(_interactive)) != 0);
			}
		}
		if (_module == nullptr) {
			_fileHandle->Seek(start, SeekOrigin::Begin);
			_module = MPT(module_create2)(stream_callbacks, this, InternalLog, nullptr, nullptr, nullptr, nullptr, nullptr, nullptr);
		}
	}

	AudioReaderMpt::~AudioReaderMpt()
	{
		if (_moduleExt != nullptr) {
			MPT(module_ext_destroy)(_moduleExt);	// (the module with it)
		} else if (_module != nullptr) {
			MPT(module_destroy)(_module);
		}
		_moduleExt = nullptr;
		_module = nullptr;
	}

	AudioReaderMpt::ModulePosition AudioReaderMpt::getModulePosition() const
	{
#if defined(WITH_THREADS)
		_requestsLock.Lock();
#endif
		ModulePosition position = _position;
#if defined(WITH_THREADS)
		_requestsLock.Unlock();
#endif
		return position;
	}

	AudioReaderMpt::ModulePosition AudioReaderMpt::withModuleRequests(ModulePosition heard) const
	{
#if defined(WITH_THREADS)
		_requestsLock.Lock();
#endif
		if (_shownPositionSeq > heard.Seq) {
			heard.Order = _shownOrder;
			heard.Row = _shownRow;
		}
		if (_shownSpeedSeq > heard.Seq) {
			heard.Speed = _shownSpeed;
		}
		if (_shownTempoSeq > heard.Seq) {
			heard.Tempo = _shownTempo;
		}
#if defined(WITH_THREADS)
		_requestsLock.Unlock();
#endif
		return heard;
	}

	void AudioReaderMpt::requestModulePosition(std::int32_t order, std::int32_t row, bool reset)
	{
#if defined(WITH_THREADS)
		_requestsLock.Lock();
#endif
		_requests.Order = order;
		_requests.Row = row;
		_requests.Reset = reset;
		_shownOrder = order;
		_shownRow = row;
		_shownPositionSeq = ++_seq;
#if defined(WITH_THREADS)
		_requestsLock.Unlock();
#endif
	}

	void AudioReaderMpt::requestModuleSpeed(std::int32_t speed)
	{
#if defined(WITH_THREADS)
		_requestsLock.Lock();
#endif
		_requests.Speed = speed;
		_shownSpeed = speed;
		_shownSpeedSeq = ++_seq;
#if defined(WITH_THREADS)
		_requestsLock.Unlock();
#endif
	}

	void AudioReaderMpt::requestModuleTempo(std::int32_t tempo)
	{
#if defined(WITH_THREADS)
		_requestsLock.Lock();
#endif
		_requests.Tempo = tempo;
		_shownTempo = tempo;
		_shownTempoSeq = ++_seq;
#if defined(WITH_THREADS)
		_requestsLock.Unlock();
#endif
	}

	void AudioReaderMpt::requestModuleChannelVolume(std::int32_t channel, float volume, std::int32_t milliseconds)
	{
		if (channel < 0 || !_hasInteractive) {
			return;
		}
		ChannelSlide slide;
		slide.Channel = channel;
		slide.From = NAN;	// (where it is when the slide starts)
		slide.To = volume;
		slide.FramesTotal = (milliseconds > 0 ? (std::int32_t)((std::int64_t)milliseconds * _frequency / 1000) : 0);
		slide.FramesDone = 0;
#if defined(WITH_THREADS)
		_requestsLock.Lock();
#endif
		// (a new slide of a channel replaces the one it had)
		for (std::size_t i = 0; i < _slides.size(); i++) {
			if (_slides[i].Channel == channel) {
				_slides.erase(_slides.begin() + i);
				break;
			}
		}
		_slides.push_back(slide);
#if defined(WITH_THREADS)
		_requestsLock.Unlock();
#endif
	}

	void AudioReaderMpt::ApplyRequests() const
	{
		if (_module == nullptr) {
			return;
		}
#if defined(WITH_THREADS)
		_requestsLock.Lock();
#endif
		Requests requests = _requests;
		_requests = {};
		_appliedSeq = _seq;

		std::int32_t channels = (MPT_HAS(module_get_num_channels) ? MPT(module_get_num_channels)(_module) : 0);
		if (requests.Order >= 0 && requests.Row >= 0 && MPT_HAS(module_set_position_order_row)) {
			// JJ2+: reset stops the notes and puts the song's volume, speed and tempo back as they were at its start
			if (requests.Reset) {
				MPT(module_set_position_seconds)(_module, 0.0);
			}
			MPT(module_set_position_order_row)(_module, requests.Order, requests.Row);
		}
		if (_hasInteractive) {
			if (requests.Speed > 0) {
				_interactive.set_current_speed(_moduleExt, requests.Speed);
			}
			if (requests.Tempo > 0) {
				_interactive.set_current_tempo(_moduleExt, requests.Tempo);
			}
			for (std::size_t i = 0; i < _slides.size(); ) {
				if (_slides[i].Channel >= channels) {
					_slides.erase(_slides.begin() + i);	// (no such channel: nothing)
					continue;
				}
				if (std::isnan(_slides[i].From)) {
					_slides[i].From = (float)_interactive.get_channel_volume(_moduleExt, _slides[i].Channel);
				}
				i++;
			}
		}

		ModulePosition position;
		if (MPT_HAS(module_get_current_order) && MPT_HAS(module_get_current_row) && MPT_HAS(module_get_current_speed) && MPT_HAS(module_get_current_tempo)) {
			position.Order = MPT(module_get_current_order)(_module);
			position.Row = MPT(module_get_current_row)(_module);
			position.Speed = MPT(module_get_current_speed)(_module);
			position.Tempo = MPT(module_get_current_tempo)(_module);
		}
		position.Seq = _appliedSeq;
		_position = position;
#if defined(WITH_THREADS)
		_requestsLock.Unlock();
#endif
	}

	bool AudioReaderMpt::StepSlides(std::int32_t frames) const
	{
		// JJ2+: the volume moves at (target - start) / time, and stops at 0 or 1 even if the target is beyond them
#if defined(WITH_THREADS)
		_requestsLock.Lock();
#endif
		bool any = !_slides.empty();
		for (std::size_t i = 0; i < _slides.size(); ) {
			ChannelSlide& s = _slides[i];
			if (std::isnan(s.From)) {
				s.From = (float)_interactive.get_channel_volume(_moduleExt, s.Channel);	// (asked for after this read began)
			}
			s.FramesDone = std::min(s.FramesDone + frames, std::max(s.FramesTotal, 0));
			float v = (s.FramesTotal > 0 ? s.From + (s.To - s.From) * ((float)s.FramesDone / s.FramesTotal) : s.To);
			bool done = (s.FramesDone >= s.FramesTotal);
			if (v <= 0.0f || v >= 1.0f) {
				v = std::clamp(v, 0.0f, 1.0f);
				done = true;
			}
			_interactive.set_channel_volume(_moduleExt, s.Channel, v);
			if (done) {
				_slides.erase(_slides.begin() + i);
			} else {
				i++;
			}
		}
#if defined(WITH_THREADS)
		_requestsLock.Unlock();
#endif
		return any;
	}

	std::int32_t AudioReaderMpt::read(void* buffer, std::int32_t bufferSize) const
	{
		if (_module == nullptr) {
			return 0;
		}

		// A single call can render less than requested without reaching the end, so keep
		// reading until the buffer is full or the module has ended (returns 0 frames)
		// Extended: what scripts asked for first; a channel volume slide moves in steps of 512 frames (about 12 ms)
		ApplyRequests();

		std::int16_t* dst = static_cast<std::int16_t*>(buffer);
		std::int32_t totalFrames = 0;
		std::int32_t framesRemaining = std::int32_t(bufferSize / (2 * sizeof(std::int16_t)));
		while (framesRemaining > 0) {
			std::int32_t frames = framesRemaining;
			if (StepSlides(std::min(frames, 512))) {
				frames = std::min(frames, 512);
			}
			std::size_t count = MPT(module_read_interleaved_stereo)(_module, _frequency, frames, dst + (totalFrames * 2));
			if (count == 0) {
				break;
			}
			totalFrames += std::int32_t(count);
			framesRemaining -= std::int32_t(count);
		}
		// Number of frames * channel count * size of sample
		return totalFrames * 2 * sizeof(std::int16_t);
	}

	void AudioReaderMpt::rewind() const
	{
		if (_module != nullptr) {
#if defined(WITH_OPENMPT_DYNAMIC)
			_openmpt_module_set_position_seconds(_module, 0.0);
#else
			openmpt_module_set_position_seconds(_module, 0.0);
#endif
		}
	}

	void AudioReaderMpt::setLooping(bool value)
	{
		if (_module != nullptr) {
			// Turn on infinite repeat if required
#if defined(WITH_OPENMPT_DYNAMIC)
			_openmpt_module_set_repeat_count(_module, value ? -1 : 0);
#else
			openmpt_module_set_repeat_count(_module, value ? -1 : 0);
#endif
		}
	}

#if defined(WITH_OPENMPT_DYNAMIC)
	bool AudioReaderMpt::TryLoadLibrary()
	{
		if (_openmptLibInitialized) {
			return (_openmptLib != nullptr);
		}

		_openmptLibInitialized = true;
		_openmptLib = ::dlopen("libopenmpt.so", RTLD_LAZY);
		if (_openmptLib == nullptr) {
			return false;
		}

		_openmpt_module_create2 = (openmpt_module_create2_t*)::dlsym(_openmptLib, "openmpt_module_create2");
		_openmpt_module_destroy = (openmpt_module_destroy_t*)::dlsym(_openmptLib, "openmpt_module_destroy");
		_openmpt_module_read_interleaved_stereo = (openmpt_module_read_interleaved_stereo_t*)::dlsym(_openmptLib, "openmpt_module_read_interleaved_stereo");
		_openmpt_module_set_position_seconds = (openmpt_module_set_position_seconds_t*)::dlsym(_openmptLib, "openmpt_module_set_position_seconds");
		_openmpt_module_set_repeat_count = (openmpt_module_set_repeat_count_t*)::dlsym(_openmptLib, "openmpt_module_set_repeat_count");

		if (_openmpt_module_create2 == nullptr || _openmpt_module_destroy == nullptr || _openmpt_module_read_interleaved_stereo == nullptr ||
			_openmpt_module_set_position_seconds == nullptr || _openmpt_module_set_repeat_count == nullptr) {
			::dlclose(_openmptLib);
			_openmptLib = nullptr;
			return false;
		}

		// (Extended: optional)
		_openmpt_module_get_current_order = (openmpt_module_get_current_order_t*)::dlsym(_openmptLib, "openmpt_module_get_current_order");
		_openmpt_module_get_current_row = (openmpt_module_get_current_row_t*)::dlsym(_openmptLib, "openmpt_module_get_current_row");
		_openmpt_module_get_current_speed = (openmpt_module_get_current_speed_t*)::dlsym(_openmptLib, "openmpt_module_get_current_speed");
		_openmpt_module_get_current_tempo = (openmpt_module_get_current_tempo_t*)::dlsym(_openmptLib, "openmpt_module_get_current_tempo");
		_openmpt_module_set_position_order_row = (openmpt_module_set_position_order_row_t*)::dlsym(_openmptLib, "openmpt_module_set_position_order_row");
		_openmpt_module_get_num_channels = (openmpt_module_get_num_channels_t*)::dlsym(_openmptLib, "openmpt_module_get_num_channels");
		_openmpt_module_ext_create = (openmpt_module_ext_create_t*)::dlsym(_openmptLib, "openmpt_module_ext_create");
		_openmpt_module_ext_destroy = (openmpt_module_ext_destroy_t*)::dlsym(_openmptLib, "openmpt_module_ext_destroy");
		_openmpt_module_ext_get_module = (openmpt_module_ext_get_module_t*)::dlsym(_openmptLib, "openmpt_module_ext_get_module");
		_openmpt_module_ext_get_interface = (openmpt_module_ext_get_interface_t*)::dlsym(_openmptLib, "openmpt_module_ext_get_interface");

		return true;
	}
#endif

	std::size_t AudioReaderMpt::stream_read_func(void* stream, void* dst, std::size_t bytes)
	{
		AudioReaderMpt* _this = static_cast<AudioReaderMpt*>(stream);
		return _this->_fileHandle->Read(dst, (unsigned long)bytes);
	}

	int AudioReaderMpt::stream_seek_func(void* stream, std::int64_t offset, int whence)
	{
		SeekOrigin origin;
		switch (whence) {
			default:
			case OPENMPT_STREAM_SEEK_SET: origin = SeekOrigin::Begin; break;
			case OPENMPT_STREAM_SEEK_CUR: origin = SeekOrigin::Current; break;
			case OPENMPT_STREAM_SEEK_END: origin = SeekOrigin::End; break;
		}

		AudioReaderMpt* _this = static_cast<AudioReaderMpt*>(stream);
		_this->_fileHandle->Seek(offset, origin);
		return 0;
	}

	std::int64_t AudioReaderMpt::stream_tell_func(void* stream)
	{
		AudioReaderMpt* _this = static_cast<AudioReaderMpt*>(stream);
		return _this->_fileHandle->GetPosition();
	}

	void AudioReaderMpt::InternalLog(const char* message, void* user)
	{
		LOGI("{}", message);
	}
}

#endif