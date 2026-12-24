#pragma once

#include "MenuSection.h"
#include "../../Resources.h"

#include <Containers/SmallVector.h>
#include <Containers/String.h>

namespace Jazz2::UI::Menu
{
	/** @brief A paragraph of a JJ2+ help page (`jjHELPPARAGRAPH`), as the menu shows it */
	struct HelpParagraph {
		/** @brief Text, already recoded from JJ2's formatting */
		String Text;
		/** @brief The image: one frame, or the frames of an animation (owned by the script's animation table) */
		SmallVector<::Jazz2::Resources::GenericGraphicResource*, 0> Frames;
		float Fps = 0.0f;
		std::int32_t PaletteOffset = -1;
		/** @brief `HELP::Image`: FLOATLEFT 0, FLOATRIGHT 1, TOPLEFT 2, TOPCENTER 3, TOPRIGHT 4, LEFT 5, RIGHT 6 */
		std::uint8_t Position = 0;
		/** @brief `STRING::Size`: MEDIUM 0, SMALL 1, LARGE 2 */
		std::uint8_t Size = 1;
		/** @brief `STRING::Alignment`: DEFAULT 0, LEFT 1, CENTER 2, RIGHT 3 */
		std::uint8_t Align = 1;
	};

	/** @brief A JJ2+ help page (`jjHELPPAGE`) */
	struct HelpPage {
		String Title;
		SmallVector<HelpParagraph, 0> Paragraphs;
	};

	/**
		@brief The in-game menu's Help (JJ2+): the pages the level's script left after `onHelp()`

		With more than one page it starts at their table of contents; on a page, Left/Right turn pages and Up/Down
		scroll a page longer than the frame.
	*/
	class HelpSection : public MenuSection
	{
	public:
		HelpSection(SmallVector<HelpPage, 0>&& pages);

		Recti GetClipRectangle(const Recti& contentBounds) override;
		void OnShow(IMenuContainer* root) override;
		void OnUpdate(float timeMult) override;
		void OnDraw(Canvas* canvas) override;
		void OnDrawClipped(Canvas* canvas) override;
		void OnTouchEvent(const nCine::TouchEvent& event, Vector2i viewSize) override;

	private:
		static constexpr std::int32_t TopLine = 31;
		static constexpr std::int32_t BottomLine = 42;

#ifndef DOXYGEN_GENERATING_OUTPUT
		struct Piece {
			// A line of text (Para < 0 for none) or a paragraph's image
			String Text;
			std::int32_t Para = -1;
			float X = 0.0f, Y = 0.0f, Scale = 1.0f;
			Alignment Align = Alignment::Left;
		};
#endif

		SmallVector<HelpPage, 0> _pages;
		SmallVector<String, 0> _titles;
		SmallVector<Piece, 0> _layout;
		std::int32_t _page;		// -1: the table of contents
		std::int32_t _selectedIndex;
		float _animation;
		float _time;
		float _scroll;
		float _height;
		float _layoutWidth;
		Vector2f _touchStart;

		void OpenPage(std::int32_t page);
		void Layout(float width);
		void Back();
	};
}
