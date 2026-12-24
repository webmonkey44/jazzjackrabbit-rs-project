#pragma once

#include "../../Main.h"

#if defined(WITH_OPENMPT) || defined(DOXYGEN_GENERATING_OUTPUT)

#include "IAudioReader.h"

#if !defined(CMAKE_BUILD) && defined(__has_include)
#	if __has_include("libopenmpt/libopenmpt.h")
#		define __HAS_LOCAL_LIBOPENMPT
#	endif
#endif
#if defined(__HAS_LOCAL_LIBOPENMPT)
#	include "libopenmpt/libopenmpt.h"
#	include "libopenmpt/libopenmpt_ext.h"
#else
#	include <libopenmpt.h>
#	include <libopenmpt_ext.h>
#endif

#include "../Threading/ThreadSync.h"
#include <Containers/SmallVector.h>

#include <memory>

#include <IO/Stream.h>

namespace nCine
{
	class IFile;

	/**
		@brief Audio reader for tracker module formats, backed by `libopenmpt`
	*/
	class AudioReaderMpt : public IAudioReader
	{
	public:
		AudioReaderMpt(std::unique_ptr<Death::IO::Stream> fileHandle, std::int32_t frequency);
		~AudioReaderMpt();

		AudioReaderMpt(const AudioReaderMpt&) = delete;
		AudioReaderMpt& operator=(const AudioReaderMpt&) = delete;

		std::int32_t read(void* buffer, std::int32_t bufferSize) const override;
		void rewind() const override;
		void setLooping(bool value) override;

		ModulePosition getModulePosition() const override;
		ModulePosition withModuleRequests(ModulePosition heard) const override;
		void requestModulePosition(std::int32_t order, std::int32_t row, bool reset) override;
		void requestModuleSpeed(std::int32_t speed) override;
		void requestModuleTempo(std::int32_t tempo) override;
		void requestModuleChannelVolume(std::int32_t channel, float volume, std::int32_t milliseconds) override;

	private:
		/** @brief Audio file handle */
		std::unique_ptr<Death::IO::Stream> _fileHandle;
		std::int32_t _frequency;
		openmpt_module* _module;
		/** @brief Extended: the module's interactive interface (speed, tempo, channel volumes), when it could be had */
		openmpt_module_ext* _moduleExt;
		openmpt_module_ext_interface_interactive _interactive;
		bool _hasInteractive;

		// Extended: what scripts ask for, done at the start of the next read (whichever thread decodes), and where the
		// module was then; guarded by _requestsLock
		struct ChannelSlide {
			std::int32_t Channel;
			float From, To;
			std::int32_t FramesTotal, FramesDone;
		};
		struct Requests {
			std::int32_t Order = -1, Row = -1;
			bool Reset = false;
			std::int32_t Speed = -1, Tempo = -1;
		};
#if defined(WITH_THREADS)
		mutable Mutex _requestsLock;
#endif
		mutable Requests _requests;
		mutable Death::Containers::SmallVector<ChannelSlide, 0> _slides;
		mutable Death::Containers::SmallVector<float, 0> _channelVolumes;
		mutable ModulePosition _position;
		// (each request's number, and what was asked for last, by the number of its request)
		std::uint32_t _seq = 0;
		mutable std::uint32_t _appliedSeq = 0;
		std::int32_t _shownOrder = -1, _shownRow = -1, _shownSpeed = -1, _shownTempo = -1;
		std::uint32_t _shownPositionSeq = 0, _shownSpeedSeq = 0, _shownTempoSeq = 0;

		void ApplyRequests() const;
		/** @brief Moves the slides on by @p frames (about to be read); whether there were any */
		bool StepSlides(std::int32_t frames) const;

#if defined(WITH_OPENMPT_DYNAMIC)
		using openmpt_module_create2_t = decltype(openmpt_module_create2);
		using openmpt_module_destroy_t = decltype(openmpt_module_destroy);
		using openmpt_module_read_interleaved_stereo_t = decltype(openmpt_module_read_interleaved_stereo);
		using openmpt_module_set_position_seconds_t = decltype(openmpt_module_set_position_seconds);
		using openmpt_module_set_repeat_count_t = decltype(openmpt_module_set_repeat_count);
		using openmpt_module_get_current_order_t = decltype(openmpt_module_get_current_order);
		using openmpt_module_get_current_row_t = decltype(openmpt_module_get_current_row);
		using openmpt_module_get_current_speed_t = decltype(openmpt_module_get_current_speed);
		using openmpt_module_get_current_tempo_t = decltype(openmpt_module_get_current_tempo);
		using openmpt_module_set_position_order_row_t = decltype(openmpt_module_set_position_order_row);
		using openmpt_module_get_num_channels_t = decltype(openmpt_module_get_num_channels);
		using openmpt_module_ext_create_t = decltype(openmpt_module_ext_create);
		using openmpt_module_ext_destroy_t = decltype(openmpt_module_ext_destroy);
		using openmpt_module_ext_get_module_t = decltype(openmpt_module_ext_get_module);
		using openmpt_module_ext_get_interface_t = decltype(openmpt_module_ext_get_interface);

		static void* _openmptLib;
		static bool _openmptLibInitialized;
		static openmpt_module_create2_t* _openmpt_module_create2;
		static openmpt_module_destroy_t* _openmpt_module_destroy;
		static openmpt_module_read_interleaved_stereo_t* _openmpt_module_read_interleaved_stereo;
		static openmpt_module_set_position_seconds_t* _openmpt_module_set_position_seconds;
		static openmpt_module_set_repeat_count_t* _openmpt_module_set_repeat_count;
		// (Extended: the position and the interactive interface; a library without them plays as before)
		static openmpt_module_get_current_order_t* _openmpt_module_get_current_order;
		static openmpt_module_get_current_row_t* _openmpt_module_get_current_row;
		static openmpt_module_get_current_speed_t* _openmpt_module_get_current_speed;
		static openmpt_module_get_current_tempo_t* _openmpt_module_get_current_tempo;
		static openmpt_module_set_position_order_row_t* _openmpt_module_set_position_order_row;
		static openmpt_module_get_num_channels_t* _openmpt_module_get_num_channels;
		static openmpt_module_ext_create_t* _openmpt_module_ext_create;
		static openmpt_module_ext_destroy_t* _openmpt_module_ext_destroy;
		static openmpt_module_ext_get_module_t* _openmpt_module_ext_get_module;
		static openmpt_module_ext_get_interface_t* _openmpt_module_ext_get_interface;

		static bool TryLoadLibrary();
#endif

		static std::size_t stream_read_func(void* stream, void* dst, std::size_t bytes);
		// `int` rather than `std::int32_t`, because this has to match libopenmpt's function-pointer type
		// exactly, and the two are distinct types wherever `std::int32_t` is `long int` (MIPS, among others)
		static int stream_seek_func(void* stream, std::int64_t offset, int whence);
		static std::int64_t stream_tell_func(void* stream);

		static void InternalLog(const char* message, void* user);
	};
}

#endif