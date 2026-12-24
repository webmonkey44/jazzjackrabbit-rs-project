#include "HelpSection.h"
#include "MenuResources.h"
#include "Tweening.h"

#include "../../../nCine/I18n.h"

using namespace Jazz2::UI::Menu::Resources;

namespace Jazz2::UI::Menu
{
	namespace
	{
		// STRING::Size as the menu's font draws it: MEDIUM 0, SMALL 1, LARGE 2
		float SizeScale(std::uint8_t size)
		{
			switch (size) {
				case 0: return 0.8f;
				case 2: return 1.0f;
				default: return 0.68f;
			}
		}

		constexpr float ParagraphGap = 5.0f;
		constexpr float ImageGap = 6.0f;
	}

	HelpSection::HelpSection(SmallVector<HelpPage, 0>&& pages)
		: _pages(std::move(pages)), _page(-1), _selectedIndex(0), _animation(0.0f), _time(0.0f), _scroll(0.0f), _height(0.0f),
			_layoutWidth(-1.0f), _touchStart(Vector2f::Zero)
	{
		for (auto& page : _pages) {
			// (the table of contents names a page by its first line)
			StringView title = page.Title;
			auto end = title.findOr('\n', title.end()).begin();
			_titles.emplace_back(title.prefix(end));
		}
		if (_pages.size() == 1) {
			_page = 0;
		}
	}

	Recti HelpSection::GetClipRectangle(const Recti& contentBounds)
	{
		return Recti(contentBounds.X, contentBounds.Y + TopLine - 1, contentBounds.W, contentBounds.H - TopLine - BottomLine + 2);
	}

	void HelpSection::OnShow(IMenuContainer* root)
	{
		MenuSection::OnShow(root);
		_animation = 0.0f;
		_layoutWidth = -1.0f;
	}

	void HelpSection::OpenPage(std::int32_t page)
	{
		_page = page;
		_scroll = 0.0f;
		_layoutWidth = -1.0f;
		_animation = 0.0f;
	}

	void HelpSection::Back()
	{
		_root->PlaySfx("MenuSelect"_s, 0.5f);
		if (_page >= 0 && _pages.size() > 1) {
			_selectedIndex = _page;
			OpenPage(-1);
		} else {
			_root->LeaveSection();
		}
	}

	void HelpSection::OnUpdate(float timeMult)
	{
		if (_animation < 1.0f) {
			_animation = std::min(_animation + timeMult * 0.016f, 1.0f);
		}
		_time += timeMult / 60.0f;

		if (_root->ActionHit(PlayerAction::Menu)) {
			Back();
			return;
		}

		if (_page < 0) {
			if (_pages.empty()) {
				if (_root->ActionHit(PlayerAction::Fire)) {
					Back();
				}
				return;
			}
			bool navUp, navDown, navSound;
			UpdateNavigation(timeMult, navUp, navDown, navSound);
			if (_root->ActionHit(PlayerAction::Fire)) {
				_root->PlaySfx("MenuSelect"_s, 0.6f);
				OpenPage(_selectedIndex);
			} else if (navUp || navDown) {
				if (navSound) _root->PlaySfx("MenuSelect"_s, 0.5f);
				_animation = 0.0f;
				std::int32_t n = (std::int32_t)_pages.size();
				_selectedIndex = (navUp ? (_selectedIndex + n - 1) : (_selectedIndex + 1)) % n;
			}
			return;
		}

		if (_root->ActionHit(PlayerAction::Fire)) {
			Back();
		} else if (_pages.size() > 1 && (_root->ActionHit(PlayerAction::Left) || _root->ActionHit(PlayerAction::Right))) {
			_root->PlaySfx("MenuSelect"_s, 0.5f);
			std::int32_t n = (std::int32_t)_pages.size();
			OpenPage((_root->ActionHit(PlayerAction::Left) ? (_page + n - 1) : (_page + 1)) % n);
		} else if (_root->ActionPressed(PlayerAction::Up)) {
			_scroll -= 4.0f * timeMult;
		} else if (_root->ActionPressed(PlayerAction::Down)) {
			_scroll += 4.0f * timeMult;
		}
	}

	void HelpSection::Layout(float width)
	{
		_layout.clear();
		_layoutWidth = width;
		float y = 0.0f;
		const HelpPage& page = _pages[_page];

		for (std::int32_t i = 0; i < (std::int32_t)page.Paragraphs.size(); i++) {
			const HelpParagraph& p = page.Paragraphs[i];
			float scale = SizeScale(p.Size);
			float lineHeight = std::max(_root->MeasureString("Wg"_s, scale).Y, 8.0f);
			Alignment align = (p.Align == 2 ? Alignment::Top : (p.Align == 3 ? Alignment::TopRight : Alignment::TopLeft));

			// The image, and where it leaves room for the text
			float imgW = 0.0f, imgH = 0.0f;
			if (!p.Frames.empty() && p.Frames[0] != nullptr) {
				imgW = (float)p.Frames[0]->FrameDimensions.X;
				imgH = (float)p.Frames[0]->FrameDimensions.Y;
			}
			float textTop = y, sideLeft = 0.0f, sideRight = 0.0f, sideUntil = y;
			if (imgW > 0.0f) {
				Piece img;
				img.Para = i;
				img.Y = y;
				switch (p.Position) {
					case 2: img.X = 0.0f; textTop = y + imgH + ImageGap; break;
					case 3: img.X = (width - imgW) * 0.5f; textTop = y + imgH + ImageGap; break;
					case 4: img.X = width - imgW; textTop = y + imgH + ImageGap; break;
					case 5: img.X = 0.0f; sideLeft = imgW + ImageGap; sideUntil = 1e9f; break;
					case 6: img.X = width - imgW; sideRight = imgW + ImageGap; sideUntil = 1e9f; break;
					case 1: img.X = width - imgW; sideRight = imgW + ImageGap; sideUntil = y + imgH; break;
					default: img.X = 0.0f; sideLeft = imgW + ImageGap; sideUntil = y + imgH; break;
				}
				_layout.push_back(std::move(img));
			}

			// The text, word by word into lines (each line as wide as the image leaves it)
			float lineY = textTop;
			StringView rest = p.Text;
			while (!rest.empty()) {
				bool beside = (lineY < sideUntil);
				float left = (beside ? sideLeft : 0.0f);
				float avail = width - left - (beside ? sideRight : 0.0f);
				// The longest run of words that fits (at least one word)
				const char* lineEnd = rest.begin();
				const char* cursor = rest.begin();
				while (cursor < rest.end()) {
					const char* wordEnd = cursor;
					while (wordEnd < rest.end() && *wordEnd == ' ') wordEnd++;
					while (wordEnd < rest.end() && *wordEnd != ' ') wordEnd++;
					if (lineEnd != rest.begin() && _root->MeasureString(StringView(rest.begin(), wordEnd - rest.begin()), scale).X > avail) {
						break;
					}
					lineEnd = cursor = wordEnd;
				}
				Piece line;
				line.Text = String(StringView(rest.begin(), lineEnd - rest.begin()));
				line.Scale = scale;
				line.Align = align;
				line.Y = lineY;
				line.X = (p.Align == 2 ? left + avail * 0.5f : (p.Align == 3 ? left + avail : left));
				_layout.push_back(std::move(line));
				lineY += lineHeight;
				rest = StringView(lineEnd, rest.end() - lineEnd);
				while (!rest.empty() && rest[0] == ' ') rest = rest.exceptPrefix(1);
			}

			float bottom = lineY;
			if (imgW > 0.0f) {
				bottom = std::max(bottom, y + imgH);
			}
			y = bottom + ParagraphGap;
		}
		_height = y;
	}

	void HelpSection::OnDraw(Canvas* canvas)
	{
		Recti contentBounds = _root->GetContentBounds();
		float centerX = contentBounds.X + contentBounds.W * 0.5f;
		float topLine = contentBounds.Y + TopLine;
		float bottomLine = contentBounds.Y + contentBounds.H - BottomLine;

		_root->DrawMenuFrame(centerX, topLine, bottomLine);

		std::int32_t charOffset = 0;
		if (_page < 0) {
			// TRANSLATORS: Header in the in-game menu (JJ2+ help pages)
			_root->DrawMenuTitle(charOffset, _("Help"), centerX, topLine);
			return;
		}

		_root->DrawMenuTitle(charOffset, _titles[_page], centerX, topLine);
		if (_pages.size() > 1) {
			char pageNum[32];
			formatString(pageNum, sizeof(pageNum), "<  %i / %i  >", _page + 1, (std::int32_t)_pages.size());
			_root->DrawStringShadow(pageNum, charOffset, centerX, bottomLine + 20.0f, IMenuContainer::FontLayer,
				Alignment::Center, Font::DefaultColor, 0.8f, 0.0f, 0.0f, 0.0f, 0.0f, 0.9f);
		}
	}

	void HelpSection::OnDrawClipped(Canvas* canvas)
	{
		Recti contentBounds = _root->GetContentBounds();
		float centerX = contentBounds.X + contentBounds.W * 0.5f;
		float topLine = contentBounds.Y + TopLine;
		float bottomLine = contentBounds.Y + contentBounds.H - BottomLine;
		std::int32_t charOffset = 0;

		if (_pages.empty()) {
			// TRANSLATORS: Shown in the in-game menu's Help when the level has no help pages
			_root->DrawStringShadow(_("This level has no help pages"), charOffset, centerX, contentBounds.Y + contentBounds.H * 0.33f,
				IMenuContainer::FontLayer, Alignment::Center, Font::DefaultColor, 0.9f, 0.4f, 0.6f, 0.6f, 0.8f, 0.88f);
			return;
		}

		if (_page < 0) {
			float y = topLine + 20.0f;
			float spacing = std::min(30.0f, (bottomLine - topLine - 30.0f) / std::max((float)_pages.size(), 1.0f));
			// (a long list follows the selected title)
			float listHeight = spacing * _pages.size();
			if (listHeight > bottomLine - topLine - 30.0f) {
				y -= std::clamp(_selectedIndex * spacing - (bottomLine - topLine) * 0.4f, 0.0f, listHeight - (bottomLine - topLine - 30.0f));
			}
			spacing = std::max(spacing, 22.0f);
			for (std::int32_t i = 0; i < (std::int32_t)_pages.size(); i++) {
				if (y > topLine - 20.0f && y < bottomLine + 20.0f) {
					_root->DrawMenuListItem(charOffset, _titles[i], centerX, y, i == _selectedIndex, _animation);
				}
				y += spacing;
			}
			return;
		}

		float width = std::min((float)contentBounds.W - 40.0f, 420.0f);
		if (_layoutWidth != width) {
			Layout(width);
		}
		float viewHeight = bottomLine - topLine - 16.0f;
		_scroll = std::clamp(_scroll, 0.0f, std::max(_height - viewHeight, 0.0f));

		float left = centerX - width * 0.5f;
		float top = topLine + 8.0f - std::round(_scroll);
		const HelpPage& page = _pages[_page];
		for (const Piece& piece : _layout) {
			float y = top + piece.Y;
			if (y > bottomLine + 4.0f) {
				continue;
			}
			if (piece.Para >= 0) {
				const HelpParagraph& p = page.Paragraphs[piece.Para];
				std::int32_t frame = 0;
				if (p.Frames.size() > 1) {
					frame = (std::int32_t)(_time * (p.Fps > 0.0f ? p.Fps : 10.0f)) % (std::int32_t)p.Frames.size();
				}
				if (p.Frames[frame] != nullptr) {
					_root->DrawGraphic(p.Frames[frame], 0, left + piece.X, y, IMenuContainer::MainLayer, p.PaletteOffset);
				}
			} else {
				// (the help's text is drawn plain, as JJ2+ draws it with SPRITE::INVERSE)
				_root->DrawStringShadow(piece.Text, charOffset, left + piece.X, y, IMenuContainer::FontLayer, piece.Align,
					Font::DefaultColor, piece.Scale, 0.0f, 0.0f, 0.0f, 0.0f, 0.88f);
			}
		}

		if (_scroll > 0.0f) {
			_root->DrawMenuEdgeGlow(centerX, topLine);
		}
		if (_scroll < _height - viewHeight) {
			_root->DrawMenuEdgeGlow(centerX, bottomLine);
		}
	}

	void HelpSection::OnTouchEvent(const nCine::TouchEvent& event, Vector2i viewSize)
	{
		if (event.type == TouchEventType::Down) {
			std::int32_t pointerIndex = event.findPointerIndex(event.actionIndex);
			if (pointerIndex != -1) {
				_touchStart = Vector2f(event.pointers[pointerIndex].x * viewSize.X, event.pointers[pointerIndex].y * viewSize.Y);
			}
		} else if (event.type == TouchEventType::Move && _page >= 0 && _touchStart != Vector2f::Zero) {
			std::int32_t pointerIndex = event.findPointerIndex(event.actionIndex);
			if (pointerIndex != -1) {
				float y = event.pointers[pointerIndex].y * viewSize.Y;
				_scroll -= y - _touchStart.Y;
				_touchStart.Y = y;
			}
		} else if (event.type == TouchEventType::Up) {
			if (_touchStart == Vector2f::Zero) {
				return;
			}
			std::int32_t pointerIndex = event.findPointerIndex(event.actionIndex);
			float x = (pointerIndex != -1 ? event.pointers[pointerIndex].x * viewSize.X : _touchStart.X);
			float dx = x - _touchStart.X;
			_touchStart = Vector2f::Zero;
			if (_page >= 0 && _pages.size() > 1 && std::abs(dx) > 50.0f) {
				std::int32_t n = (std::int32_t)_pages.size();
				_root->PlaySfx("MenuSelect"_s, 0.5f);
				OpenPage((dx > 0.0f ? (_page + n - 1) : (_page + 1)) % n);
			} else if (_page < 0 && !_pages.empty()) {
				_root->PlaySfx("MenuSelect"_s, 0.6f);
				OpenPage(_selectedIndex);
			}
		}
	}
}
