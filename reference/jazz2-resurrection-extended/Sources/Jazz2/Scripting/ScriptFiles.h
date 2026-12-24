#pragma once

#include "../../Main.h"

#include <memory>

#include <Containers/StringView.h>
#include <IO/Stream.h>

namespace Jazz2::Scripting
{
	/** @brief Opens a file a script asks for by name: from `Content`, the level script's folder or the game's data folder, nowhere else (Extended) */
	std::unique_ptr<Death::IO::Stream> OpenScriptFile(Death::Containers::StringView path);
	/** @brief Sets the folder of the level's script, searched after `Content` and before `Source` (Extended) */
	void SetScriptDir(Death::Containers::StringView dir);
}
