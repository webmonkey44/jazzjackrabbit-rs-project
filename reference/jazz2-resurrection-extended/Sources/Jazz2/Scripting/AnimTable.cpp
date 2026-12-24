#if defined(WITH_ANGELSCRIPT)

#include "AnimTable.h"
#include "ScriptFiles.h"
#include "Images/Images.h"
#include "../ContentResolver.h"

#include "../../nCine/Graphics/Texture.h"

#include <algorithm>
#include <cstring>

using namespace nCine;

namespace Jazz2::Scripting
{
	using namespace Legacy;
	using namespace Resources;

	AnimTable::AnimTable()
	{
		std::memset(_sets, 0, sizeof(_sets));
		std::memset(_tried, 0, sizeof(_tried));
		// Number 0 is nothing: an animation of one empty frame
		_anims.emplace_back(0);
		_anims[0].frameCount = 1;
		_frames.emplace_back();
		// JJ2 has the font first
		Load(46, OwnSet, {});
		// Extended: and the players' sets always (JJ2 has every set, in this order), so jjPLAYER::curAnim never
		// depends on when a set was first asked for
		for (std::uint32_t set : { 47u, 55u, 61u, 89u }) {
			Load(set, OwnSet, {});
		}
	}

	std::uint32_t AnimTable::GetFirstAnim(std::uint32_t set)
	{
		if (set >= MaxSets) {
			return 0;
		}
		if (_sets[set] == 0 && set < FirstCustomSet && !_tried[set]) {
			Load(set, OwnSet, {});
		}
		return _sets[set];
	}

	void AnimTable::SetFirstAnim(std::uint32_t set, std::uint32_t firstAnim)
	{
		if (set < MaxSets) {
			_sets[set] = firstAnim;
			_tried[set] = 1;
		}
	}

	jjANIMATION* AnimTable::GetAnim(std::uint32_t index)
	{
		return (index < _anims.size() ? &_anims[index] : nullptr);
	}

	jjANIMFRAME* AnimTable::GetFrame(std::uint32_t index)
	{
		return (index < _frames.size() ? &_frames[index] : nullptr);
	}

	std::uint32_t AnimTable::GetCurFrame(std::uint32_t anim, std::uint32_t frame)
	{
		const jjANIMATION* a = GetAnim(anim);
		return (a == nullptr || a->frameCount == 0 ? 0 : a->FirstFrame + frame % a->frameCount);
	}

	jjANIMATION& AnimTable::AnimAt(std::uint32_t index)
	{
		while (index >= _anims.size()) {
			_anims.emplace_back((std::uint32_t)_anims.size());
		}
		return _anims[index];
	}

	jjANIMFRAME& AnimTable::FrameAt(std::uint32_t index)
	{
		while (index >= _frames.size()) {
			_frames.emplace_back();
		}
		return _frames[index];
	}

	bool AnimTable::Load(std::uint32_t set, std::uint32_t fileSet, StringView filename, std::int32_t firstAnimToOverwrite, std::int32_t firstFrameToOverwrite)
	{
		if (set >= MaxSets) {
			return false;
		}
		_tried[set] = 1;
		if (fileSet == OwnSet) {
			fileSet = set;
		}
		if (filename.empty()) {
			if (fileSet >= FirstPlusSet) {
				filename = "plus.j2a"_s;
				fileSet -= FirstPlusSet;
			} else {
				filename = "Anims.j2a"_s;
			}
		}

		std::unique_ptr<Stream> s = OpenScriptFile(filename);
		if (s == nullptr || !s->IsValid() || s->GetSize() < 28) {
			return false;
		}
		// ALIB header (as Compatibility::JJ2Anims reads it), then the ANIM set asked for
		if (s->ReadValueAsLE<std::uint32_t>() != 0x42494C41 || s->ReadValueAsLE<std::uint32_t>() != 0x00BEBA00) {
			return false;
		}
		for (std::int32_t i = 0; i < 4; i++) {	// header length, version, file length, CRC
			s->ReadValueAsLE<std::uint32_t>();
		}
		std::int32_t setCount = s->ReadValueAsLE<std::int32_t>();
		if (setCount <= 0 || setCount > 4096 || fileSet >= (std::uint32_t)setCount) {
			return false;
		}
		std::uint32_t setAddress = 0;
		for (std::uint32_t i = 0; i <= fileSet; i++) {
			setAddress = s->ReadValueAsLE<std::uint32_t>();
		}
		s->Seek(setAddress, SeekOrigin::Begin);
		if (s->ReadValueAsLE<std::uint32_t>() != 0x4D494E41) {
			return false;
		}
		std::uint8_t animCount = s->ReadValue<std::uint8_t>();
		/*std::uint8_t sndCount =*/ s->ReadValue<std::uint8_t>();
		std::int32_t totalFrames = s->ReadValueAsLE<std::uint16_t>();
		/*std::uint32_t cumulativeSndIndex =*/ s->ReadValueAsLE<std::uint32_t>();
		std::int32_t infoC = s->ReadValueAsLE<std::int32_t>(), infoU = s->ReadValueAsLE<std::int32_t>();
		std::int32_t frameC = s->ReadValueAsLE<std::int32_t>(), frameU = s->ReadValueAsLE<std::int32_t>();
		std::int32_t imageC = s->ReadValueAsLE<std::int32_t>(), imageU = s->ReadValueAsLE<std::int32_t>();
		/*sample block*/ s->ReadValueAsLE<std::int32_t>(); s->ReadValueAsLE<std::int32_t>();
		Compatibility::JJ2Block infoBlock(s, infoC, infoU);
		Compatibility::JJ2Block frameBlock(s, frameC, frameU);
		auto images = std::make_shared<Compatibility::JJ2Block>(s, imageC, imageU);

		std::uint32_t anim = (firstAnimToOverwrite >= 0 ? firstAnimToOverwrite : (std::uint32_t)_anims.size());
		std::uint32_t frame = (firstFrameToOverwrite >= 0 ? firstFrameToOverwrite : (std::uint32_t)_frames.size());
		if (anim > _anims.size() || frame > _frames.size()) {
			return false;
		}
		_sets[set] = anim;
		for (std::int32_t i = 0; i < animCount; i++) {
			jjANIMATION& a = AnimAt(anim++);
			a.frameCount = infoBlock.ReadUInt16();
			a.fps = infoBlock.ReadInt16();
			a.FirstFrame = frame;
			infoBlock.DiscardBytes(4);
			for (std::int32_t k = 0; k < a.frameCount && totalFrames > 0; k++, totalFrames--) {
				jjANIMFRAME& f = FrameAt(frame++);
				std::int16_t w = frameBlock.ReadInt16(), h = frameBlock.ReadInt16();
				f.coldSpotX = frameBlock.ReadInt16();
				f.coldSpotY = frameBlock.ReadInt16();
				f.hotSpotX = frameBlock.ReadInt16();
				f.hotSpotY = frameBlock.ReadInt16();
				f.gunSpotX = frameBlock.ReadInt16();
				f.gunSpotY = frameBlock.ReadInt16();
				std::int32_t imageAddr = frameBlock.ReadInt32();
				/*std::int32_t maskAddr =*/ frameBlock.ReadInt32();
				if (w < 0 || h < 0 || w > 1024 || h > 1024) {
					w = h = 0;
				}
				f.SetSource(images, imageAddr, w, h);
			}
		}
		return true;
	}

	void AnimTable::LoadSheet(std::uint32_t set, const std::uint8_t* pixels, std::int32_t width, std::int32_t height, std::int32_t frameWidth, std::int32_t frameHeight,
		std::int32_t spacingX, std::int32_t spacingY, std::int32_t startX, std::int32_t startY, const std::vector<std::int32_t>& coldSpotYOffsets,
		std::int32_t firstAnimToOverwrite, std::int32_t firstFrameToOverwrite)
	{
		if (set >= MaxSets || frameWidth <= 0 || frameHeight <= 0 || frameWidth > 1024 || frameHeight > 1024 || spacingX < 0 || spacingY < 0 || startX < 0 || startY < 0) {
			return;
		}
		std::uint32_t anim = (firstAnimToOverwrite >= 0 ? firstAnimToOverwrite : (std::uint32_t)_anims.size());
		std::uint32_t frame = (firstFrameToOverwrite >= 0 ? firstFrameToOverwrite : (std::uint32_t)_frames.size());
		if (anim > _anims.size() || frame > _frames.size()) {
			return;
		}
		_tried[set] = 1;
		_sets[set] = anim;
		std::size_t row = 0;
		for (std::int32_t y = startY; y + frameHeight <= height; y += frameHeight + spacingY, row++) {
			jjANIMATION& a = AnimAt(anim++);
			a.FirstFrame = frame;
			a.frameCount = 0;
			a.fps = 10;
			std::int32_t ground = 0;
			for (std::int32_t x = startX; x + frameWidth <= width; x += frameWidth + spacingX) {
				// Trimmed to its opaque pixels; an empty cell ends the animation
				std::int32_t l = frameWidth, t = frameHeight, r = -1, b = -1;
				for (std::int32_t cy = 0; cy < frameHeight; cy++) {
					for (std::int32_t cx = 0; cx < frameWidth; cx++) {
						if (pixels[(y + cy) * width + x + cx] != 0) {
							l = std::min(l, cx); r = std::max(r, cx);
							t = std::min(t, cy); b = std::max(b, cy);
						}
					}
				}
				if (r < 0) {
					break;
				}
				std::vector<std::uint8_t> data((r - l + 1) * (b - t + 1));
				for (std::int32_t cy = t; cy <= b; cy++) {
					std::memcpy(&data[(cy - t) * (r - l + 1)], &pixels[(y + cy) * width + x + l], r - l + 1);
				}
				if (a.frameCount == 0) {
					ground = b + 1 - frameHeight / 2 - (row < coldSpotYOffsets.size() ? coldSpotYOffsets[row] : 0);
				}
				jjANIMFRAME& f = FrameAt(frame++);
				f.SetPixels(std::move(data), r - l + 1, b - t + 1);
				f.hotSpotX = f.coldSpotX = f.gunSpotX = (std::int16_t)(l - frameWidth / 2);
				f.hotSpotY = f.gunSpotY = (std::int16_t)(t - frameHeight / 2);
				f.coldSpotY = (std::int16_t)(f.hotSpotY - ground);
				f.Transparent = false;
				a.frameCount++;
			}
		}
	}

	bool AnimTable::LoadFrames(std::uint32_t anim, const std::vector<std::vector<std::uint8_t>>& frames, const std::vector<std::pair<std::uint32_t, std::uint32_t>>& sizes,
		std::int32_t hotSpotX, std::int32_t hotSpotY, std::int32_t coldSpotYOffset, std::int32_t firstFrameToOverwrite, std::int16_t fps)
	{
		// As JJ2+ 6.6d (st158, st159): the hot spot is the one given plus what was trimmed off the left and top, the
		// gun spot the same, the cold spot right below the first frame (moved by the offset) and as far from the hot
		// spot in every frame after it
		std::uint32_t frame = (firstFrameToOverwrite >= 0 ? (std::uint32_t)firstFrameToOverwrite : (std::uint32_t)_frames.size());
		if (frame > _frames.size() || anim >= _anims.size() || frames.empty() || frames.size() > UINT16_MAX) {
			return false;
		}
		std::uint32_t first = frame;
		std::int32_t dist = 0;
		for (std::size_t k = 0; k < frames.size(); k++) {
			std::int32_t w = (std::int32_t)sizes[k].first, h = (std::int32_t)sizes[k].second;
			const std::vector<std::uint8_t>& px = frames[k];
			std::int32_t l = w, t = h, r = -1, b = -1;
			for (std::int32_t y = 0; y < h; y++) {
				for (std::int32_t x = 0; x < w; x++) {
					if (px[(std::size_t)y * w + x] != 0) {
						l = std::min(l, x); r = std::max(r, x);
						t = std::min(t, y); b = std::max(b, y);
					}
				}
			}
			std::vector<std::uint8_t> data;
			std::int32_t fw, fh;
			if (r < 0) {
				l = t = 0;
				data.assign(1, 0);
				fw = fh = 1;
			} else {
				fw = r - l + 1;
				fh = b - t + 1;
				data.resize((std::size_t)fw * fh);
				for (std::int32_t y = t; y <= b; y++) {
					std::memcpy(&data[(std::size_t)(y - t) * fw], &px[(std::size_t)y * w + l], fw);
				}
			}
			std::int16_t hx = (std::int16_t)(hotSpotX + l), hy = (std::int16_t)(hotSpotY + t);
			if (k == 0) {
				dist = -fh + coldSpotYOffset - hy;
			}
			jjANIMFRAME& f = FrameAt(frame++);
			f.SetPixels(std::move(data), fw, fh);
			f.hotSpotX = f.coldSpotX = f.gunSpotX = hx;
			f.hotSpotY = f.gunSpotY = hy;
			f.coldSpotY = (std::int16_t)(hy + dist);
			f.Transparent = false;
		}
		jjANIMATION& a = AnimAt(anim);
		a.frameCount = (std::uint16_t)frames.size();
		a.fps = fps;
		a.FirstFrame = first;
		return true;
	}

	bool AnimTable::FramesForSave(std::uint32_t anim, std::uint32_t& width, std::uint32_t& height, std::vector<std::vector<std::uint8_t>>& frames, std::int16_t& fps)
	{
		// As JJ2+ 6.6d (st158, st159): one picture as large as all frames laid over each other by their hot spots
		const jjANIMATION* a = GetAnim(anim);
		if (a == nullptr || a->frameCount == 0) {
			return false;
		}
		static const jjANIMFRAME Empty;
		std::vector<const jjANIMFRAME*> fs;
		std::int32_t minX = INT32_MAX, minY = INT32_MAX;
		for (std::uint32_t k = 0; k < a->frameCount; k++) {
			const jjANIMFRAME* f = GetFrame(a->FirstFrame + k);
			if (f == nullptr) {
				f = &Empty;
			}
			fs.push_back(f);
			minX = std::min(minX, (std::int32_t)f->hotSpotX);
			minY = std::min(minY, (std::int32_t)f->hotSpotY);
		}
		std::int32_t w = INT32_MIN, h = INT32_MIN;
		for (const jjANIMFRAME* f : fs) {
			w = std::max(w, f->hotSpotX - minX + f->width);
			h = std::max(h, f->hotSpotY - minY + f->height);
		}
		if (w <= 0 || h <= 0 || !Images::SizeOk((std::uint32_t)w, (std::uint32_t)h)) {
			return false;
		}
		frames.clear();
		for (const jjANIMFRAME* f : fs) {
			const std::vector<std::uint8_t>& px = f->GetPixels();
			std::vector<std::uint8_t> pic((std::size_t)w * h, 0);
			std::int32_t ox = f->hotSpotX - minX, oy = f->hotSpotY - minY;
			for (std::int32_t y = 0; y < f->height; y++) {
				for (std::int32_t x = 0; x < f->width; x++) {
					std::size_t i = (std::size_t)y * f->width + x;
					pic[(std::size_t)(oy + y) * w + ox + x] = (i < px.size() ? px[i] : 0);
				}
			}
			frames.push_back(std::move(pic));
		}
		width = (std::uint32_t)w;
		height = (std::uint32_t)h;
		fps = a->fps;
		return true;
	}

	void AnimTable::Allocate(std::uint32_t set, const std::vector<std::uint32_t>& frameCounts)
	{
		std::uint64_t total = _frames.size();
		for (std::uint32_t n : frameCounts) {
			total += n;
		}
		if (set >= MaxSets || total > 1000000) {
			return;
		}
		_tried[set] = 1;
		_sets[set] = (std::uint32_t)_anims.size();
		for (std::uint32_t n : frameCounts) {
			jjANIMATION& a = AnimAt((std::uint32_t)_anims.size());
			a.frameCount = (std::uint16_t)n;
			a.fps = 10;
			a.FirstFrame = (std::uint32_t)_frames.size();
			_frames.resize(_frames.size() + n);
		}
	}

	GenericGraphicResource* AnimTable::GetGraphics(std::uint32_t curFrame)
	{
		return GetGraphics(curFrame != 0 ? GetFrame(curFrame) : nullptr);
	}

	GenericGraphicResource* AnimTable::GetGraphics(jjANIMFRAME* f)
	{
		if (f == nullptr || f->width <= 0 || f->height <= 0 || ContentResolver::Get().IsHeadless()) {
			return nullptr;
		}
		if (f->Graphics == nullptr || f->GraphicsVersion != f->Version) {
			const auto& pixels = f->GetPixels();
			if (f->Graphics != nullptr) {
				_retired.push_back(std::move(f->Graphics));
			}
			auto g = std::make_unique<GenericGraphicResource>();
			g->Flags = GenericGraphicResourceFlags::Indexed;
			g->FrameDimensions = Vector2i(f->width, f->height);
			g->FrameConfiguration = Vector2i(1, 1);
			g->FrameCount = 1;
			g->AnimDuration = 0.0f;
			g->Coldspot = g->Gunspot = Vector2i(ContentResolver::InvalidValue, ContentResolver::InvalidValue);
			g->TextureDiffuse = std::make_unique<Texture>("ScriptFrame", Texture::Format::R8, f->width, f->height);
			g->TextureDiffuse->LoadFromTexels(pixels.data(), 0, 0, f->width, f->height);
			g->TextureDiffuse->SetMinFiltering(SamplerFilter::Nearest);
			g->TextureDiffuse->SetMagFiltering(SamplerFilter::Nearest);
			f->Graphics = std::move(g);
			f->GraphicsVersion = f->Version;
		}
		// The script may move the spot at any time
		f->Graphics->Hotspot = Vector2i(-f->hotSpotX, -f->hotSpotY);
		return f->Graphics.get();
	}

	void AnimTable::ReleaseRetired()
	{
		_retired.clear();
	}
}

#endif
