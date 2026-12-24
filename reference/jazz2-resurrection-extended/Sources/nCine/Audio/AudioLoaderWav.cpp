#include "AudioLoaderWav.h"
#include "AudioReaderWav.h"
#include "../../Main.h"

#include <algorithm>
#include <cstring>

#include <Base/Memory.h>

using namespace Death::IO;
using namespace Death::Memory;

namespace nCine
{
	AudioLoaderWav::AudioLoaderWav(std::unique_ptr<Stream> fileHandle)
		: IAudioLoader(std::move(fileHandle))
	{
		if (!_fileHandle->IsValid()) {
			return;
		}

		// Extended: the chunks are walked instead of being expected at fixed places, and no size is taken on trust, as
		// levels come with sound files of their own
		char id[4];
		_fileHandle->Read(id, 4);
		bool valid = (strncmp(id, "RIFF", 4) == 0);
		_fileHandle->ReadValueAsLE<std::uint32_t>();
		_fileHandle->Read(id, 4);
		if (!valid || strncmp(id, "WAVE", 4) != 0) {
			LOGW("Invalid WAV signature");
			return;
		}

		// (a packed file can only be read forwards, and may not know its size)
		std::int64_t position = 12;
		const std::int64_t knownSize = _fileHandle->GetSize();
		const std::int64_t fileSize = (knownSize > 0 ? knownSize : INT32_MAX);
		std::int32_t bytesPerSample = 0, numChannels = 0, frequency = 0;
		while (position + 8 <= fileSize) {
			if (_fileHandle->Read(id, 4) != 4) {
				break;
			}
			std::int64_t size = _fileHandle->ReadValueAsLE<std::uint32_t>();
			std::int64_t start = position + 8, consumed = 0;
			if (strncmp(id, "fmt ", 4) == 0 && size >= 16) {
				std::uint16_t format = _fileHandle->ReadValueAsLE<std::uint16_t>();
				numChannels = _fileHandle->ReadValueAsLE<std::uint16_t>();
				frequency = _fileHandle->ReadValueAsLE<std::int32_t>();
				/*std::uint32_t byteRate =*/ _fileHandle->ReadValueAsLE<std::uint32_t>();
				/*std::uint16_t blockAlign =*/ _fileHandle->ReadValueAsLE<std::uint16_t>();
				bytesPerSample = _fileHandle->ReadValueAsLE<std::uint16_t>() / 8;
				consumed = 16;
				if (format == 0xFFFE && size >= 26) {
					// WAVE_FORMAT_EXTENSIBLE, the format is the start of the GUID
					_fileHandle->Seek(8, SeekOrigin::Current);
					format = _fileHandle->ReadValueAsLE<std::uint16_t>();
					consumed = 26;
				}
				if (format != 1) {
					LOGW("WAV data is not in PCM format");
					return;
				}
			} else if (strncmp(id, "data", 4) == 0) {
				_dataOffset = start;
				_dataSize = (std::int32_t)std::min<std::int64_t>(std::min(size, fileSize - start), INT32_MAX / 2);
				break;
			}
			size += (size & 1);
			if (size > consumed && _fileHandle->Seek(size - consumed, SeekOrigin::Current) < 0) {
				break;
			}
			position = start + size;
		}

		if ((bytesPerSample != 1 && bytesPerSample != 2) || (numChannels != 1 && numChannels != 2) || frequency <= 0 || _dataSize <= 0) {
			LOGW("Unsupported WAV file");
			return;
		}

		_bytesPerSample = bytesPerSample;
		_numChannels = numChannels;
		_frequency = frequency;
		_numSamples = _dataSize / (_numChannels * _bytesPerSample);
		_duration = float(_numSamples) / _frequency;
		LOGD("Duration: {:.2}s, channels: {}, frequency: {} Hz", _duration, _numChannels, _frequency);

		_hasLoaded = true;
	}

	std::unique_ptr<IAudioReader> AudioLoaderWav::createReader()
	{
		return std::make_unique<AudioReaderWav>(std::move(_fileHandle), _bytesPerSample, _dataOffset, _dataSize);
	}
}
