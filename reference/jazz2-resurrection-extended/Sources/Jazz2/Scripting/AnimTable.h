#pragma once

#if defined(WITH_ANGELSCRIPT) || defined(DOXYGEN_GENERATING_OUTPUT)

#include "JJ2PlusDefinitions.h"
#include "../Compatibility/JJ2Block.h"

#include <deque>
#include <memory>
#include <vector>

namespace Jazz2::Scripting
{
	/**
		@brief The animation sets, animations and frames scripts see (Extended)

		JJ2 keeps every animation in one array and every frame in another: a set is the number of its first animation,
		an animation the number of its first frame. As in JJ2+, a set takes its place at the end of both arrays when it's
		loaded, and is 0 until then; the ones of the game's own files are loaded once a script asks for them. The rows
		are the script objects themselves, so whatever a script writes to them counts everywhere.
	*/
	class AnimTable
	{
	public:
		static constexpr std::uint32_t MaxSets = 512;
		/** @brief First set kept in `plus.j2a` */
		static constexpr std::uint32_t FirstPlusSet = 128;
		/** @brief First set scripts can use for their own animations (`ANIM::CUSTOM[0]`) */
		static constexpr std::uint32_t FirstCustomSet = 142;
		/** @brief `fileSetID` that stands for the set itself */
		static constexpr std::uint32_t OwnSet = 2048;

		AnimTable();

		/** @brief Returns the first animation of a set (loading a set of the game first), 0 if it's not loaded */
		std::uint32_t GetFirstAnim(std::uint32_t set);
		void SetFirstAnim(std::uint32_t set, std::uint32_t firstAnim);
		Legacy::jjANIMATION* GetAnim(std::uint32_t index);
		Legacy::jjANIMFRAME* GetFrame(std::uint32_t index);
		/** @brief Returns the frame number (`curFrame`) of a frame of an animation */
		std::uint32_t GetCurFrame(std::uint32_t anim, std::uint32_t frame);

		/** @brief Loads a set of a .j2a file */
		bool Load(std::uint32_t set, std::uint32_t fileSet, StringView filename, std::int32_t firstAnimToOverwrite = -1, std::int32_t firstFrameToOverwrite = -1);
		/** @brief Loads a set from a grid of cells, each row an animation */
		void LoadSheet(std::uint32_t set, const std::uint8_t* pixels, std::int32_t width, std::int32_t height, std::int32_t frameWidth, std::int32_t frameHeight,
			std::int32_t spacingX, std::int32_t spacingY, std::int32_t startX, std::int32_t startY, const std::vector<std::int32_t>& coldSpotYOffsets,
			std::int32_t firstAnimToOverwrite, std::int32_t firstFrameToOverwrite);
		/** @brief Puts frames of a picture file into an animation (`jjANIMATION::load()`): each trimmed to what isn't 0 */
		bool LoadFrames(std::uint32_t anim, const std::vector<std::vector<std::uint8_t>>& frames, const std::vector<std::pair<std::uint32_t, std::uint32_t>>& sizes,
			std::int32_t hotSpotX, std::int32_t hotSpotY, std::int32_t coldSpotYOffset, std::int32_t firstFrameToOverwrite, std::int16_t fps);
		/** @brief An animation's frames as pictures of one size, each placed by its hot spot (`jjANIMATION::save()`) */
		bool FramesForSave(std::uint32_t anim, std::uint32_t& width, std::uint32_t& height, std::vector<std::vector<std::uint8_t>>& frames, std::int16_t& fps);
		/** @brief Makes room for a set of empty frames */
		void Allocate(std::uint32_t set, const std::vector<std::uint32_t>& frameCounts);

		/** @brief Returns the frame as a graphic resource to draw (its only frame), or `nullptr` */
		Resources::GenericGraphicResource* GetGraphics(std::uint32_t curFrame);
		/** @overload */
		Resources::GenericGraphicResource* GetGraphics(Legacy::jjANIMFRAME* f);
		/** @brief Drops textures that were replaced, once nothing drawn can refer to them */
		void ReleaseRetired();

	private:
		std::uint32_t _sets[MaxSets];
		std::uint8_t _tried[MaxSets];
		std::deque<Legacy::jjANIMATION> _anims;
		std::deque<Legacy::jjANIMFRAME> _frames;
		std::vector<std::unique_ptr<Resources::GenericGraphicResource>> _retired;

		Legacy::jjANIMATION& AnimAt(std::uint32_t index);
		Legacy::jjANIMFRAME& FrameAt(std::uint32_t index);
	};
}

#endif
