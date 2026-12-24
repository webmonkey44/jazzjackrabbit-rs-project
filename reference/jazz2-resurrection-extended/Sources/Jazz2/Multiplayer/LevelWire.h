#pragma once

#include <CommonBase.h>

#if defined(WITH_MULTIPLAYER) || defined(DOXYGEN_GENERATING_OUTPUT)

#include <IO/MemoryStream.h>
#include <IO/Stream.h>

namespace Jazz2::Multiplayer::LevelWire
{
	using Death::IO::MemoryStream;
	using Death::IO::Stream;

	/**
		@brief Converts a level between the cache layout and the layout 3.9.0 peers exchange

		Protocol 3.9.0 streams levels in upstream's versioned level format (`Formats::LevelFile` version 1).
		It differs from the cache layout this tree reads in two places only: a `u16` version after the file
		type, and an author string after the display name. A version 1 level may also use the X-ray and
		blur-behind layer renderers, which become default layers here, and embedded tile sets, which are refused.
		Data after the compressed body (MLLE weapons, original JJ2 data) is kept as is.
	*/
	/** @brief Cache layout to the 3.9.0 wire layout, `false` if the source isn't a level */
	bool ToWire(Stream& source, MemoryStream& target);
	/** @brief 3.9.0 wire layout to the cache layout, `false` if the source isn't a level this tree can read */
	bool FromWire(Stream& source, MemoryStream& target);
}

#endif
