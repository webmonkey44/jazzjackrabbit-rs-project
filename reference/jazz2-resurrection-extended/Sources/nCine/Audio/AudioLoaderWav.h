#pragma once

#include "IAudioLoader.h"

namespace nCine
{
	/**
		@brief Audio loader for the WAVE (`.wav`) format
	*/
	class AudioLoaderWav : public IAudioLoader
	{
	public:
		explicit AudioLoaderWav(std::unique_ptr<Death::IO::Stream> fileHandle);

		AudioLoaderWav(const AudioLoaderWav&) = delete;
		AudioLoaderWav& operator=(const AudioLoaderWav&) = delete;

		std::unique_ptr<IAudioReader> createReader() override;

	private:
		std::int64_t _dataOffset = 0;
		std::int32_t _dataSize = 0;
	};
}
