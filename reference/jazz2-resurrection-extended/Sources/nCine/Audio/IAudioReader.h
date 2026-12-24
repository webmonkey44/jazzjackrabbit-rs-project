#pragma once

#include "../../Main.h"

namespace nCine
{
	/**
		@brief Interface for an audio reader
		
		Decodes audio samples on demand from a file opened by an @ref IAudioLoader. Stream players
		call @ref read() repeatedly to refill their buffer queue.
	*/
	class IAudioReader
	{
	public:
		virtual ~IAudioReader() { }

		/**
		 * @brief Decodes audio data into the specified buffer
		 *
		 * @param buffer		Destination buffer
		 * @param bufferSize	Buffer size in bytes
		 * @return Number of bytes actually written
		 */
		virtual std::int32_t read(void* buffer, std::int32_t bufferSize) const = 0;

		/** @brief Rewinds the reader back to the beginning */
		virtual void rewind() const = 0;

		/** @brief Enables native stream looping if the format supports it */
		virtual void setLooping(bool value) { }

		/** @brief Extended: where a module is in its song (JJ2+ scripts' `jjGetModOrder()`...), `-1` where it is not one */
		struct ModulePosition {
			std::int32_t Order = -1, Row = -1, Speed = -1, Tempo = -1;
			/** @brief How many of the script's requests the module had done by then */
			std::uint32_t Seq = 0;
		};

		/** @brief Extended: the module's position at the start of the last chunk read */
		virtual ModulePosition getModulePosition() const { return {}; }
		/** @brief Extended: @p heard (a position from earlier read) with what was asked for since shown in its place (as
		 *         JJ2+ shows a jump or a new speed at once) */
		virtual ModulePosition withModuleRequests(ModulePosition heard) const { return heard; }
		/** @brief Extended: jumps to a row of an order (with @p reset, as from the song's start) at the next chunk read */
		virtual void requestModulePosition(std::int32_t order, std::int32_t row, bool reset) { }
		/** @brief Extended: sets the module's speed (ticks per row) at the next chunk read */
		virtual void requestModuleSpeed(std::int32_t speed) { }
		/** @brief Extended: sets the module's tempo at the next chunk read */
		virtual void requestModuleTempo(std::int32_t tempo) { }
		/** @brief Extended: slides a channel's volume (1 is the module's own) to @p volume over @p milliseconds of music */
		virtual void requestModuleChannelVolume(std::int32_t channel, float volume, std::int32_t milliseconds) { }
	};

#ifndef DOXYGEN_GENERATING_OUTPUT
	// Fallback reader used when the audio file extension is not recognized
	class InvalidAudioReader : IAudioReader
	{
	public:
		inline std::int32_t read(void* buffer, std::int32_t bufferSize) const override { return 0; }
		inline void rewind() const override { };
	};
#endif
}
