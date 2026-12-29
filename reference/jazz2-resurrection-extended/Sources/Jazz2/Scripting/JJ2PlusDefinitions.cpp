#if defined(WITH_ANGELSCRIPT)

#include "JJ2PlusDefinitions.h"
#include "../Compatibility/JJ2Data.h"
#include "../Compatibility/JJ2Level.h"
#include "../Compatibility/JJ2OriginalData.h"
#include "ScriptLight.h"
#include "ObjectPresets.h"
#include "LevelScriptLoader.h"
#include "AnimTable.h"
#include "ScriptFiles.h"
#include "Images/Images.h"

#include "../LevelHandler.h"
#include "../ContentResolver.h"
#include "../Actors/ActorBase.h"
#include "../Actors/Player.h"
#include "../Actors/Weapons/ShotBase.h"
#include "../Actors/Weapons/BlasterShot.h"
#include "../Actors/Weapons/BouncerShot.h"
#include "../Actors/Weapons/ElectroShot.h"
#include "../Actors/Weapons/FreezerShot.h"
#include "../Actors/Weapons/PepperShot.h"
#include "../Actors/Weapons/RFShot.h"
#include "../Actors/Weapons/SeekerShot.h"
#include "../Actors/Weapons/ToasterShot.h"
#include "../Actors/Enemies/Bosses/BossBase.h"
#include "../Actors/Collectibles/CollectibleBase.h"
#if defined(WITH_MULTIPLAYER)
#include "../Multiplayer/MpLevelHandler.h"
#include "../Actors/Multiplayer/PlayerOnServer.h"
#endif
#include "../Compatibility/JJ2Block.h"
#include "../Tiles/TileMap.h"
#include "../Compatibility/AnimSetMapping.h"
#include "../Compatibility/EventConverter.h"
#include "../Compatibility/JJ2Strings.h"
#include "../UI/HUD.h"
#include "../UI/InGameConsole.h"

#include "../../nCine/Audio/AudioBuffer.h"
#include "../../nCine/Audio/AudioBufferPlayer.h"

#include "../../nCine/Application.h"
#include "../../nCine/Base/Random.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <limits>
#include <regex>
#include <IO/FileSystem.h>
#include <IO/Compression/DeflateStream.h>	// zlib

#include <Containers/DateTime.h>
#include <Containers/StringConcatenable.h>
#include <Containers/StringStl.h>
#include <Containers/StringUtils.h>

using namespace Jazz2::Tiles;

namespace Jazz2::Scripting
{
	static void Unimplemented(const char* sourceName) {
		auto ctx = asGetActiveContext();
		if (ctx != nullptr) {
			const char* sectionName;
			std::int32_t lineNumber = ctx->GetLineNumber(0, nullptr, &sectionName);
			LOGW("{} (called from \"{}:{}\")", sourceName, sectionName, lineNumber);
		} else {
			LOGW("{}", sourceName);
		}
	}

#if defined(DEATH_TRACE)
// Extended: once per function, scripts can call these thousands of times per frame
#	define noop() do { static bool logged = false; if (!logged) { logged = true; Unimplemented(NCINE_CURRENT_FUNCTION); } } while (false)
#else
#	define noop() do {} while (false)
#endif

	// A filename that came from a script has to stay inside the game's own data directory. `fs::CombinePath()`
	// normalizes nothing, so without this a downloaded level could read or overwrite any file the process can
	// open just by prefixing enough `..` segments.
	static bool IsScriptFileNameSafe(StringView filename) {
		if (filename.empty() || fs::IsAbsolutePath(filename)) {
			return false;
		}

		// Walked as path segments rather than searched as a substring, so only a real `..` segment is rejected
		// and a filename that merely contains dots ("save..1.asdat") still works
		const char* begin = filename.data();
		const char* end = begin + filename.size();
		const char* segment = begin;
		for (const char* it = begin; it <= end; it++) {
			if (it == end || *it == '/' || *it == '\\') {
				if (it - segment == 2 && segment[0] == '.' && segment[1] == '.') {
					return false;
				}
				segment = it + 1;
			}
		}
		return true;
	}

	// Extended: the folder of the level's script (a pack's level keeps its files there)
	static String ScriptDir;

	void SetScriptDir(StringView dir) {
		ScriptDir = dir;
	}

	// The path of a file next to the level's script, or an empty string (Extended)
	static String FindNearScript(StringView path) {
		if (ScriptDir.empty()) {
			return {};
		}
		String nearPath = fs::FindPathCaseInsensitive(fs::CombinePath(ScriptDir, path));
		return (fs::IsReadableFile(nearPath) ? nearPath : String{});
	}

	// Opens a file requested by a script: tries the converted content first, then the level script's folder, then
	// the original "Source" directory (where a level's custom/original files live), so scripts can load files by
	// their original name
	std::unique_ptr<Stream> OpenScriptFile(StringView path) {
		if (!IsScriptFileNameSafe(path)) {
			return nullptr;
		}
		// JAZZ2_INCLUDE_DIR=DIR is searched first (script checks against files outside of "Source")
		if (const char* testDir = std::getenv("JAZZ2_INCLUDE_DIR")) {
			if (String testPath = fs::FindPathCaseInsensitive(fs::CombinePath(StringView(testDir), path))) {
				return fs::Open(testPath, FileAccess::Read);
			}
		}
		auto& resolver = ContentResolver::Get();
		auto s = resolver.OpenContentFile(path);
		if (s != nullptr && s->IsValid()) {
			return s;
		}
		if (String nearPath = FindNearScript(path)) {
			return fs::Open(nearPath, FileAccess::Read);
		}
		return resolver.OpenSourceFile(path);
	}

	// Extended: picture files for scripts (Scripting/Images), any format but AVIF; what JJ2+ can't read, it doesn't
	// load either (a 1x1 map, false), so no script that works in JJ2+ sees a difference
	static bool ReadScriptPicture(StringView filename, Images::Animation& out) {
		auto stream = OpenScriptFile(filename);
		if (stream == nullptr || !stream->IsValid()) {
			return false;
		}
		std::int64_t size = stream->GetSize();
		if (size <= 0 || size > 256 * 1024 * 1024) {
			return false;
		}
		std::vector<std::uint8_t> data((std::size_t)size);
		if (stream->Read(data.data(), size) != size) {
			return false;
		}
		return Images::Decode(data.data(), data.size(), out);
	}

	static void PaletteColors(const Legacy::jjPAL& palette, std::uint8_t (&out)[256][3]) {
		for (std::int32_t i = 0; i < 256; i++) {
			const auto& c = palette.getConstColor((std::uint8_t)i);
			out[i][0] = c.red;
			out[i][1] = c.green;
			out[i][2] = c.blue;
		}
	}

	// `jjPAL::findNearestColor()` of colours given as they are
	static std::uint8_t NearestColor(const std::uint8_t (&pal)[256][3], std::uint8_t r, std::uint8_t g, std::uint8_t b) {
		std::int32_t bestIndex = 16, bestDistance = INT32_MAX;
		for (std::int32_t i = 16; i < 256; i++) {
			std::int32_t dr = pal[i][0] - r, dg = pal[i][1] - g, db = pal[i][2] - b;
			std::int32_t distance = dr * dr + dg * dg + db * db;
			if (distance < bestDistance) {
				bestDistance = distance;
				bestIndex = i;
			}
		}
		return (std::uint8_t)bestIndex;
	}

	// A file in the source folder only, its extension made `ext` (as jjSTREAM::save() does with ".asdat")
	static bool SaveScriptFile(StringView filename, StringView ext, const std::vector<std::uint8_t>& data) {
		if (!IsScriptFileNameSafe(filename) || filename.contains('/') || filename.contains('\\') || filename.contains(':') || filename.contains(".."_s)) {
			return false;
		}
		String name;
		auto dot = filename.findLast('.');
		if (dot && StringUtils::lowercase(filename.suffix(dot.end())) == StringUtils::lowercase(ext)) {
			name = filename;
		} else {
			name = (dot ? filename.prefix(dot.begin()) : filename) + "."_s + ext;
		}
		auto s = fs::Open(fs::CombinePath(ContentResolver::Get().GetSourcePath(), name), FileAccess::Write);
		if (!s->IsValid()) {
			return false;
		}
		s->Write(data.data(), (std::int64_t)data.size());
		return true;
	}

	// Without a format: JJ2+'s own way (a PNG of one frame as JJ2+ writes it, else a GIF); else Extended's IMAGE::Format
	static bool SaveScriptPicture(StringView filename, std::int32_t format, const Images::Frames& f) {
		if (format < 0) {
			format = (f.List->size() == 1 ? -2 : 0);
		}
		switch (format) {
			case -2: return SaveScriptFile(filename, "png"_s, Images::EncodePng(f, true));
			case 0: return SaveScriptFile(filename, "gif"_s, Images::EncodeGif(f));
			case 1: return SaveScriptFile(filename, "png"_s, Images::EncodePng(f, false));
			case 2: return SaveScriptFile(filename, "webp"_s, Images::EncodeWebP(f));
			default: return false;
		}
	}

	// The path of an original file ("Source"), or an empty string
	String FindOriginalFile(StringView path) {
		if (const char* testDir = std::getenv("JAZZ2_INCLUDE_DIR")) {
			String testPath = fs::FindPathCaseInsensitive(fs::CombinePath(StringView(testDir), path));
			if (fs::IsReadableFile(testPath)) {
				return testPath;
			}
		}
		if (String nearPath = FindNearScript(path)) {
			return nearPath;
		}
		String sourcePath = fs::FindPathCaseInsensitive(fs::CombinePath(ContentResolver::Get().GetSourcePath(), path));
		return (fs::IsReadableFile(sourcePath) ? sourcePath : String{});
	}

	// Returns true if any pixel in the given AABB is solid in the sprite (collision) layer's mask. Read-only
	// (DestructType::None), so it never destroys tiles. Only the sprite layer carries collision masks in this engine.
	static bool IsRegionMasked(const AABBf& aabb) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto tileMap = owner->GetLevelHandler()->TileMap();
		if (tileMap == nullptr) {
			return false;
		}
		Tiles::TileCollisionParams params = { Tiles::TileDestructType::None, false };
		return !tileMap->IsTileEmpty(aabb, params);
	}

	namespace Legacy
	{
		namespace
		{
			// Clamps a float to a 0-255 color channel with rounding
			static std::uint8_t ClampChannel(float value) {
				if (value <= 0.0f) return 0;
				if (value >= 255.0f) return 255;
				return (std::uint8_t)(value + 0.5f);
			}

			// Linearly blends an original channel toward a target by the given opacity (1.0 = fully replace)
			// Extended: as JJ2+ 6.6d (st53, st56): the change is cut toward zero and not clamped, so an opacity outside
			// 0..1 wraps around
			static std::uint8_t BlendChannel(std::uint8_t orig, std::uint8_t target, float opacity) {
				return (std::uint8_t)(orig + (std::int32_t)((float)((std::int32_t)target - (std::int32_t)orig) * opacity));
			}

			// Extended: the palette range rules of JJ2+ 6.6d's jjPAL methods (st54, st55): index 0 is never written by a
			// range that starts there (it starts at 1, one entry shorter), and the end is 8-bit, so a range reaching
			// past 255 wraps to an empty one (fill, copyFrom) or around to index 0 (gradient, which counts entries)
			static void PaletteRange(std::uint8_t& start, std::uint8_t& length) {
				if (start == 0) {
					start = 1;
					length = (std::uint8_t)(length - 1);
				}
			}

			// Converts an RGB color to HSL with all components normalized to the 0..1 range
			static void RgbToHsl(std::uint8_t R, std::uint8_t G, std::uint8_t B, float& h, float& s, float& l) {
				float r = R / 255.0f, g = G / 255.0f, b = B / 255.0f;
				float mx = std::max(r, std::max(g, b));
				float mn = std::min(r, std::min(g, b));
				l = (mx + mn) * 0.5f;
				if (mx == mn) {
					h = 0.0f;
					s = 0.0f;
					return;
				}
				float d = mx - mn;
				s = (l > 0.5f ? d / (2.0f - mx - mn) : d / (mx + mn));
				if (mx == r) {
					h = (g - b) / d + (g < b ? 6.0f : 0.0f);
				} else if (mx == g) {
					h = (b - r) / d + 2.0f;
				} else {
					h = (r - g) / d + 4.0f;
				}
				h /= 6.0f;
			}

			static float Hue2Rgb(float p, float q, float t) {
				if (t < 0.0f) t += 1.0f;
				if (t > 1.0f) t -= 1.0f;
				if (t < 1.0f / 6.0f) return p + (q - p) * 6.0f * t;
				if (t < 1.0f / 2.0f) return q;
				if (t < 2.0f / 3.0f) return p + (q - p) * (2.0f / 3.0f - t) * 6.0f;
				return p;
			}

			// Converts an HSL color (all components in the 0..1 range) back to RGB
			static void HslToRgb(float h, float s, float l, std::uint8_t& R, std::uint8_t& G, std::uint8_t& B) {
				float rf, gf, bf;
				if (s <= 0.0f) {
					rf = gf = bf = l;
				} else {
					float q = (l < 0.5f ? l * (1.0f + s) : l + s - l * s);
					float p = 2.0f * l - q;
					rf = Hue2Rgb(p, q, h + 1.0f / 3.0f);
					gf = Hue2Rgb(p, q, h);
					bf = Hue2Rgb(p, q, h - 1.0f / 3.0f);
				}
				R = ClampChannel(rf * 255.0f);
				G = ClampChannel(gf * 255.0f);
				B = ClampChannel(bf * 255.0f);
			}

			// Converts a sprite-palette index (as used by the canvas drawing functions) to an RGBA color with the given alpha
			static Colorf PaletteIndexToColor(std::uint8_t index, float alpha) {
				std::uint32_t c = ContentResolver::Get().GetPalettes()[index];
				return Colorf((c & 0xFF) / 255.0f, ((c >> 8) & 0xFF) / 255.0f, ((c >> 16) & 0xFF) / 255.0f, alpha);
			}

			// Maps a JJ2 sprite blend mode + parameter to an alpha value for solid/canvas drawing (best effort: opaque
			// unless a translucent/blend mode supplies an explicit alpha)
			static float SpriteModeToAlpha(std::uint32_t mode, std::uint8_t param) {
				switch (mode) {
					case spriteType_BLENDNORMAL:
						return param / 255.0f;
					case spriteType_TRANSLUCENT:
					case spriteType_TRANSLUCENTPALSHIFT:
						return 0.5f;
					default:
						return 1.0f;
				}
			}

			// Extended: a frame of jjAnimFrames as a graphic resource of one frame
			static GenericGraphicResource* ResolveCurFrame(LevelScriptLoader* owner, std::uint32_t sprite, std::int32_t& frameOut) {
				frameOut = 0;
				return owner->GetAnimTable().GetGraphics(sprite);
			}

			static bool IsFlippedX(std::int32_t direction) {
				return (direction < 0);
			}
			static bool IsFlippedY(std::int32_t direction) {
				return ((direction >= 64 && direction <= 127) || direction < -64);
			}

			// Draws a single animation frame of a resolved graphic onto a HUD canvas, following the HUD::DrawElement
			// pattern. The sprite is anchored at the frame's hotspot, optionally flipped (direction < 0 or negative
			// scale), scaled and rotated (angle in JJ2 units where 1024 = a full turn). Indexed graphics draw through
			// the palette-remap shader against the live sprite palette (so they recolor with jjPalette).
			static void DrawSpriteFrame(UI::HUD* hud, std::uint16_t z, GenericGraphicResource* base, std::int32_t frame,
					float x, float y, std::int8_t direction, float scaleX, float scaleY, std::int32_t angle,
					std::uint32_t mode, std::uint8_t param) {
				if (base == nullptr || base->TextureDiffuse == nullptr || base->FrameCount <= 0 || base->FrameConfiguration.X <= 0) {
					return;
				}
				if (frame < 0) {
					frame = 0;
				} else if (frame >= base->FrameCount) {
					frame = base->FrameCount - 1;
				}

				bool flipX = IsFlippedX(direction);
				bool flipY = IsFlippedY(direction);
				if (scaleX < 0.0f) { flipX = !flipX; scaleX = -scaleX; }
				if (scaleY < 0.0f) { flipY = !flipY; scaleY = -scaleY; }

				const Recti spriteRect = base->GetFrameRect(frame);
				Vector2f size(spriteRect.W * scaleX, spriteRect.H * scaleY);
				// Anchor the sprite at its hotspot, so the given coordinates are where the hotspot lands
				const Vector2i frameAnchor = base->GetFrameAnchor(frame, flipX, flipY);
				Vector2f pos(x - frameAnchor.X * scaleX, y - frameAnchor.Y * scaleY);

				Vector2i texSize = base->TextureDiffuse->GetSize();
				const Recti& frameRect = spriteRect;
				float wFrac = (float)frameRect.W / texSize.X;
				float hFrac = (float)frameRect.H / texSize.Y;
				Vector4f texCoords(wFrac, (float)frameRect.X / texSize.X,
					hFrac, (float)frameRect.Y / texSize.Y);
				if (flipX) { texCoords.X = -wFrac; texCoords.Y += wFrac; }
				if (flipY) { texCoords.Z = -hFrac; texCoords.W += hFrac; }

				// Extended: BRIGHTNESS darkens as JJ2 does (128 is as it is; brighter than that is not drawn)
				float light = (mode == spriteType_BRIGHTNESS ? std::min(param / 128.0f, 1.0f) : 1.0f);
				Colorf color(light, light, light, SpriteModeToAlpha(mode, param));
				float angleRad = angle * fTwoPi / 1024.0f;
				// Indexed sprites recolor via the shared sprite palette (offset 0, or a shifted copy for PALSHIFT); pre-baked
				// RGBA sprites use -1
				std::int32_t paletteOffset = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetSpritePaletteOffset(
					(base->Flags & GenericGraphicResourceFlags::Indexed) == GenericGraphicResourceFlags::Indexed, mode, param);
				hud->DrawTexture(*base->TextureDiffuse.get(), pos, z, size, texCoords, color,
					mode == spriteType_BLENDLIGHTEN, angleRad, paletteOffset);
			}
		}

		// Native actor that hosts a script-controlled jjOBJ: each frame it applies the object's own velocity, runs the
		// script behavior (a jjVOIDFUNCOBJ function or a jjBEHAVIORINTERFACE object) over the jjOBJ, then syncs the
		// resulting position back to the actor. This is what makes jjAddObject objects script-controllable.
		//
		// Extended: it is a boss (and so an enemy), so the native combat rules apply to script objects as JJ2's apply
		// to its objects: player shots, TNT and special moves take its `energy` (HANDLING::HURTBYBULLET with
		// `isTarget`), touching it hurts the player (HANDLING::ENEMY), its hitbox is the frame in `curFrame`, and
		// `jjP.activateBoss()` shows its energy in the boss bar. With no energy left the behavior gets STATE::KILL
		// instead of the actor perishing natively; what it draws with jjDrawSprite* shows in the world.
		class ScriptLegacyObject : public Actors::Bosses::BossBase
		{
			DEATH_RUNTIME_OBJECT(Actors::Bosses::BossBase);

		public:
			ScriptLegacyObject(LevelScriptLoader* levelScripts, jjOBJ* obj)
				: _levelScripts(levelScripts), _obj(obj)
			{
				// Takes ownership of the single reference created by AddScriptControlledObject
				_obj->_wrapper = this;
			}
			~ScriptLegacyObject()
			{
				if (_obj != nullptr) {
					// Mark the script-facing object inactive, then drop the hosted reference
					_obj->_wrapper = nullptr;
					_obj->Release();
				}
			}

			jjOBJ* GetObject() const {
				return _obj;
			}

			// Extended: what a player's shot does to it is JJ2's (see LevelScriptLoader::ShotHitsObject())
			bool OnHandleCollision(Actors::ActorBase* other) override
			{
				if (auto* shot = runtime_cast<Actors::Weapons::ShotBase>(other)) {
					if (_levelScripts->ShotHitsObject(shot, this)) {
						return true;
					}
				}
				return Actors::Bosses::BossBase::OnHandleCollision(other);
			}

			// Marks the object for removal at the end of the frame (SetState is protected, so the jjOBJ proxy routes
			// deleteObject/deactivate through here)
			void Remove() {
				SetState(Actors::ActorState::IsDestroyed, true);
			}
			// Toggles whether other actors/players collide with this object as a solid
			void SetSolid(bool solid) {
				SetState(Actors::ActorState::IsSolidObject, solid);
			}

			void OnEmitLights(SmallVectorImpl<LightEmitter>& lights) override
			{
				if (_obj->lightType != 0) {
					EmitScriptLight(lights, _obj->lightType, _obj->light, Vector2f(_obj->xPos, _obj->yPos), (std::uint32_t)_levelHandler->GetElapsedFrames() + (std::uint32_t)_obj->xPos);
				}
			}

			// Shows this object's energy in the boss bar (jjPLAYER::activateBoss)
			bool ActivateAsBoss()
			{
				// The behavior may have just given it its energy (called from inside it), so take it now
				SyncFromObject();
				auto* levelHandler = runtime_cast<LevelHandler>(_levelHandler);
				if (levelHandler != nullptr && _health > 0) {
					levelHandler->SetActiveBoss(std::static_pointer_cast<Actors::Bosses::BossBase>(shared_from_this()));
					_isActiveBoss = true;
				}
				return _isActiveBoss;
			}

			bool OnActivatedBoss() override
			{
				return true;
			}

		protected:
			Task<bool> OnActivatedAsync(const Actors::ActorActivationDetails& details) override
			{
				_obj->xPos = _obj->xOrg = _pos.X;
				_obj->yPos = _obj->yOrg = _pos.Y;
				// The script behavior drives the object; don't apply engine gravity by default
				SetState(Actors::ActorState::ApplyGravitation | Actors::ActorState::CanBeFrozen |
					Actors::ActorState::CollideWithTileset, false);
				// Collides by the box of its current frame (OnUpdateHitbox), not per pixel of a native animation
				SetState(Actors::ActorState::CollideWithOtherActors | Actors::ActorState::SkipPerPixelCollisions, true);
				_health = _maxHealth = 1;
				SyncFromObject();
				async_return true;
			}

			void OnUpdate(float timeMult) override
			{
				// Extended: the behavior runs in the game ticks, see Tick()
			}

		public:
			// JJ2 runs every object once a game tick (70 a second), in the order of their numbers, at the start of
			// the tick (LevelScriptLoader::TickScriptObjects())
			void Tick()
			{
				// Energy the engine took since the last tick (shots, special moves; see OnPerish for the last of it)
				// (JJ2 counts a hit down as it processes the object, before the shots of the tick hit it again)
				if (_obj->justHit > 0) {
					_obj->justHit--;
				}
				if (_health != _syncedHealth && _obj->state != sKILL) {
					if (_health < _syncedHealth) {
						_obj->justHit = 5;	// JJ2 shows the hit for 5 ticks
					}
					_obj->energy = (std::int8_t)std::clamp(_health, 0, 127);
				}

				// (a bullet tests what it touches before it moves; it may be gone then)
				if (!_levelScripts->BulletHitsObjects(this) || GetState(Actors::ActorState::IsDestroyed)) {
					return;
				}

				RunBehavior();

				// Apply the (possibly script-adjusted) position/facing to the actor and expose the current frame
				MoveInstantly(Vector2f(_obj->xPos, _obj->yPos), Actors::MoveType::Absolute | Actors::MoveType::Force);
				SetFacingLeft(_obj->direction < 0);
				SyncFromObject();

				if (_platformCalled) {
					_platformCalled = false;
					CarryPlayers(Vector2f(_obj->xPos - _platformOld.X, _obj->yPos - _platformOld.Y));
				}
			}

			// Extended: jjOBJ::bePlatform(), called by the behavior every tick with where the object was before it moved
			void BePlatform(float xOld, float yOld, std::int32_t width, std::int32_t height)
			{
				_platform = _platformCalled = true;
				_platformOld = Vector2f(xOld, yOld);
				_platformSize = Vector2i(width, height);
				SetSolid(true);
			}

			// Extended: jjOBJ::clearPlatform(), lets go of the players standing on it
			void ClearPlatform()
			{
				if (!_platform) {
					return;
				}
				_platform = _platformCalled = false;
				SetSolid(false);
				for (auto* player : _levelHandler->GetPlayers()) {
					if (player->GetCarryingObject() == this) {
						player->CancelCarryingObject(this);
					}
				}
			}

			// Moves the players standing on it along, as MovingPlatform does
			void CarryPlayers(Vector2f diff)
			{
				AABBf aabb = AABBInner;
				aabb.T -= 4.0f;
				for (auto* player : _levelHandler->GetPlayers()) {
					if (player->GetCarryingObject() == this) {
						AABBf aabb3 = aabb;
						aabb3.T -= 4.0f;
						if (aabb3.Overlaps(player->AABBInner) && player->GetState(Actors::ActorState::ApplyGravitation)) {
							bool success = false;
							Vector2f adjustedPos = player->GetPos() + diff;
							for (std::int32_t i = 0; i < 8; i++) {
								if (player->MoveInstantly(adjustedPos, Actors::MoveType::Absolute)) {
									success = true;
									break;
								}
								adjustedPos.Y -= 0.5f;
							}
							if (!success) {
								player->MoveInstantly(Vector2f(0.0f, diff.Y), Actors::MoveType::Relative);
							}
							player->UpdateCarryingObject(this);
						} else {
							player->CancelCarryingObject();
						}
					} else if (aabb.Overlaps(player->AABBInner) && player->GetSpeed().Y >= diff.Y && !player->CanMoveVertically()) {
						player->UpdateCarryingObject(this);
					}
				}
			}

			void OnUpdateHitbox() override
			{
				// The box of the frame in curFrame (JJ2: the frame's own size and hotspot), mirrored when facing left
				const jjANIMFRAME* frame = (_obj->curFrame != 0 ? _levelScripts->GetAnimTable().GetFrame(_obj->curFrame) : nullptr);
				if (frame == nullptr || frame->width <= 0 || frame->height <= 0) {
					AABBInner = AABBf(_pos.X - 8.0f, _pos.Y - 8.0f, _pos.X + 8.0f, _pos.Y + 8.0f);
					return;
				}
				float left = (_obj->direction < 0 ? _pos.X - frame->hotSpotX - frame->width : _pos.X + frame->hotSpotX);
				float top = _pos.Y + frame->hotSpotY;
				AABBInner = AABBf(left, top, left + frame->width, top + frame->height);
				// A platform of a size of its own is that big around its position
				if (_platform && _platformSize.X > 0) {
					AABBInner.L = _pos.X - _platformSize.X * 0.5f;
					AABBInner.R = AABBInner.L + _platformSize.X;
				}
				if (_platform && _platformSize.Y > 0) {
					AABBInner.T = _pos.Y - _platformSize.Y * 0.5f;
					AABBInner.B = AABBInner.T + _platformSize.Y;
				}
			}

			void OnHealthChanged(Actors::ActorBase* collider) override
			{
				// The behavior shows hits itself (it sees the energy go down)
			}

			bool OnPerish(Actors::ActorBase* collider) override
			{
				// JJ2: the object is not removed, its behavior gets STATE::KILL (and does the explosion, the removal or,
				// for a boss, its dying)
				if (_obj->state != sKILL) {
					_obj->state = sKILL;
					AddScoreToCollider(collider);
				}
				_obj->energy = 0;
				_syncedHealth = 0;
				ReleaseBoss();
				return false;
			}

			bool OnTileDeactivated() override
			{
				// Far from every player: the behavior gets STATE::DEACTIVATE (and deactivates the object), unless the
				// object never deactivates or is the active boss
				if (_isActiveBoss || !_obj->_deactivates) {
					return false;
				}
				_obj->state = sDEACTIVATE;
				RunBehavior();
				return true;
			}

		private:
			LevelScriptLoader* _levelScripts;
			jjOBJ* _obj;
			std::int32_t _syncedHealth = 1;
			bool _isActiveBoss = false;
			bool _platform = false;
			bool _platformCalled = false;
			Vector2f _platformOld;
			Vector2i _platformSize;

		public:
			// Inside another script call the natively spawned objects are the caller's (@p nested)
			void RunBehavior(bool nested = false)
			{
				asIScriptFunction* behaviorFunc = _obj->behavior;
				asIScriptObject* behaviorObj = _obj->behavior;
				if (behaviorFunc == nullptr && behaviorObj == nullptr) {
					_levelScripts->RunNativeBehavior(_obj, (std::uint32_t)_obj->behavior);
					return;
				}
				if (!nested) {
					_levelScripts->PullNativeObjects();
				}
				asIScriptEngine* engine = _levelScripts->GetEngine();
				asIScriptContext* ctx = engine->RequestContext();
				if (behaviorObj != nullptr) {
					// Extended: a reference of our own for the call: onBehave() often sets obj.behavior to something
					// else, which drops the jjOBJ's reference while the object's method still runs
					behaviorObj->AddRef();
					asIScriptFunction* onBehave = behaviorObj->GetObjectType()->GetMethodByDecl("void onBehave(jjOBJ@ obj)");
					if (onBehave != nullptr) {
						ctx->Prepare(onBehave);
						ctx->SetObject(behaviorObj);
						ctx->SetArgObject(0, _obj);
						ExecuteBehavior(ctx);
					}
					ctx->Unprepare();
					behaviorObj->Release();
				} else {
					behaviorFunc->AddRef();	// (the same for a delegate)
					ctx->Prepare(behaviorFunc);
					ctx->SetArgObject(0, _obj);
					ExecuteBehavior(ctx);
					ctx->Unprepare();
					behaviorFunc->Release();
				}
				engine->ReturnContext(ctx);
				if (!nested) {
					_levelScripts->PushNativeObjects();
				}
			}

		private:

			// The engine side follows the jjOBJ: energy, score and how players and their shots treat it
			void SyncFromObject()
			{
				std::int32_t energy = _obj->energy;
				_health = std::max(energy, 0);
				if (_health > _maxHealth) {
					_maxHealth = _health;
				}
				_syncedHealth = _health;
				_scoreValue = _obj->points;

				bool alive = (energy > 0 && _obj->state != sKILL);
				_canHurtPlayer = (alive && _obj->_playerHandling == 0);		// HANDLING::ENEMY
				// Shots hit ENEMY and SPECIAL objects that don't ignore them (isTarget is only for seekers, as in JJ2+).
				// A SPECIAL object of scripted collisions is left out: the shot flies on through it, see OnHandleCollision()
				std::uint32_t handling = _obj->_playerHandling;
				bool scriptedSpecial = (handling == 8 && _obj->_scriptedCollisions && _obj->_bulletHandling == 0);
				CanCollideWithShots = (alive && (handling == 0 || handling == 8) && _obj->_bulletHandling != 1 && !scriptedSpecial);
				SetState(Actors::ActorState::IsInvulnerable, !CanCollideWithShots);
				if (!alive) {
					ReleaseBoss();
				}
			}

			// A boss out of energy leaves the boss bar without ending the level (the script ends it after its dying)
			void ReleaseBoss()
			{
				if (_isActiveBoss) {
					_isActiveBoss = false;
					if (auto* levelHandler = runtime_cast<LevelHandler>(_levelHandler)) {
						levelHandler->SetActiveBoss(nullptr);
					}
				}
			}

			static void ExecuteBehavior(asIScriptContext* ctx)
			{
				std::int32_t r = ctx->Execute();
				if (r == asEXECUTION_EXCEPTION) {
					LOGE("An exception \"{}\" occurred in \"{}\". Please correct the code and try again.",
						ctx->GetExceptionString(), ctx->GetExceptionFunction()->GetDeclaration());
				}
			}
		};

		void jjTEXTAPPEARANCE::constructor(void* self) {
			new(self) jjTEXTAPPEARANCE{};
		}
		void jjTEXTAPPEARANCE::constructorMode(std::uint32_t mode, void* self) {
			auto* appearance = new(self) jjTEXTAPPEARANCE{};
			*appearance = mode;
		}

		// The values the real JJ2+ gives for each mode
		jjTEXTAPPEARANCE& jjTEXTAPPEARANCE::operator=(std::uint32_t mode) {
			*this = jjTEXTAPPEARANCE{};
			if (mode > 6) {
				return *this;
			}

			escapes = (mode == 1 ? 2 : 1);
			caret = ch_SPECIAL;
			newline = ch_HIDE;
			pipe = ch_HIDE;
			section = ch_HIDE;
			switch (mode) {
				case 0: // NORMAL
					skipInitialHash = true;
					pipe = ch_SPECIAL;
					section = ch_SPECIAL;
					break;
				case 1: // DARK
					skipInitialHash = true;
					section = ch_SPECIAL;
					break;
				case 2: // RIGHTALIGN
					tilde = ch_HIDE;
					align = align_RIGHT;
					break;
				case 3: // BOUNCE
					yAmp = 1;
					spacing = 0;
					tilde = ch_HIDE;
					break;
				case 4: // SPIN
					xAmp = 1;
					yAmp = 1;
					at = ch_SPECIAL;
					hash = ch_SPECIAL;
					section = ch_SPECIAL;
					tilde = ch_SPECIAL;
					break;
				case 6: // CHAT
					pipe = ch_SPECIAL;
					section = ch_SPECIAL;
					break;
			}
			return *this;
		}

		// Width of the widest line of a text, in the letters of the font whose first frame is `font` (as in JJ2+)
		static std::int32_t MeasureText(AnimTable& table, std::uint32_t font, StringView text, const jjTEXTAPPEARANCE& a)
		{
			using ap = jjTEXTAPPEARANCE;
			std::int32_t widest = 0, x = 0, spacing = a.spacing;
			// Spaces of text that moves are wider
			std::int32_t space = (a.xAmp != 0 ? (font == table.GetAnim(table.GetFirstAnim(46))->FirstFrame ? 7 : 15) : (a.yAmp != 0 ? 16 : 7));
			std::size_t i = (a.skipInitialHash && !text.empty() && text[0] == '#' ? 1 : 0);
			while (i < text.size()) {
				std::uint8_t c = (std::uint8_t)text[i++];
				std::int32_t next = (i < text.size() ? (std::uint8_t)text[i] : -1);
				if (c == 0) {
					break;
				}
				if (c == '\\' && a.escapes != 0 && next >= '1' && next <= '9') {
					x += (a.escapes == 2 ? 2 : 0);
					i++;
					continue;
				}

				ap::ch_ treatment = ap::ch_DISPLAY;
				switch (c) {
					case '@': treatment = a.at; break;
					case '^': treatment = a.caret; break;
					case '#': treatment = a.hash; break;
					case '\n': treatment = a.newline; break;
					case '|': treatment = a.pipe; break;
					case 0xA7: treatment = a.section; break;
					case '~': treatment = a.tilde; break;
				}
				if ((c == '@' && treatment == ap::ch_SPECIAL) || (c == '\n' && treatment != ap::ch_HIDE)) {
					widest = std::max(widest, x);
					x = 0;
					continue;
				}
				std::int32_t frame = (std::int32_t)c - 32;
				if (treatment == ap::ch_HIDE) {
					frame = -1;
				} else if (treatment == ap::ch_SPECIAL) {
					if (c == '^') {
						// The infinity sign
						frame = 95;
					} else {
						if (c == 0xA7 && next >= 0) {
							spacing = '0' - next;
							i++;
						}
						continue;
					}
				}

				x += spacing;
				if (!a.monospace) {
					if (c == ' ') {
						x += space;
					} else if (frame < 0) {
						x += 1;
					} else {
						auto* letter = table.GetFrame(font + (std::uint32_t)frame);
						x += (letter != nullptr ? letter->width : 1);
					}
				}
			}
			return std::max(widest, x);
		}

		// Extended: a text laid out in lines of letters, as JJ2+ draws it (the Rust port's script/draw.rs layout())
		struct TextLetter {
			std::uint32_t Frame;
			std::int32_t X, Y;
			std::uint8_t Shift;
			std::int32_t At;
		};
		struct TextLine {
			std::int32_t Width = 0;
			SmallVector<TextLetter, 0> Letters;
		};

		void LayoutText(AnimTable& table, std::uint32_t font, StringView text, const jjTEXTAPPEARANCE& a, std::int32_t lineHeight, SmallVector<TextLine, 0>& lines)
		{
			using ap = jjTEXTAPPEARANCE;
			// The first colour of the | (and \1 to \9) colours, the letters are drawn in 64 to 71; the # colours by place
			static constexpr std::uint8_t PipeColors[10] = { 64, 16, 24, 32, 40, 48, 56, 72, 80, 88 };
			static constexpr std::int8_t HashShift[8] = { 0, 8, 16, -48, -40, -32, -24, -16 };
			auto width = [&](std::uint32_t f) -> std::int32_t {
				auto* letter = table.GetFrame(font + f);
				return (letter != nullptr ? (std::int32_t)letter->width : 1);
			};
			lines.clear();
			lines.emplace_back();
			// The spaces of text that moves are wider (but not in the medium font)
			auto* medium = table.GetAnim(table.GetFirstAnim(46));
			std::int32_t space = (a.xAmp != 0 ? (medium != nullptr && font == medium->FirstFrame ? 7 : 15) : (a.yAmp != 0 ? 16 : 7));
			std::int32_t x = 0, y = 0, spacing = a.spacing, color = -1;
			std::size_t pipes = 0;
			bool hash = false;
			std::size_t i = (a.skipInitialHash && !text.empty() && text[0] == '#' ? 1 : 0);
			while (i < text.size()) {
				std::size_t at = i;
				std::uint8_t c = (std::uint8_t)text[i++];
				std::int32_t next = (i < text.size() ? (std::uint8_t)text[i] : -1);
				if (c == 0) {
					break;
				}
				std::int32_t treat;
				switch (c) {
					case '@': treat = a.at; break;
					case '^': treat = a.caret; break;
					case '#': treat = a.hash; break;
					case '\n': treat = a.newline; break;
					case '|': treat = a.pipe; break;
					case 0xA7: treat = a.section; break;
					case '~': treat = a.tilde; break;
					default: treat = ap::ch_DISPLAY; break;
				}
				std::int32_t frame = (c >= 32 ? (std::int32_t)c - 32 : -1);
				if (c == '\\' && a.escapes != 0 && next >= '1' && next <= '9') {
					x += (a.escapes == 2 ? 2 : 0);
					lines.back().Width = x;
					color = PipeColors[next - '0'];
					hash = false;
					i++;
					continue;
				}
				if ((c == '@' && treat == ap::ch_SPECIAL) || (c == '\n' && treat != ap::ch_HIDE)) {
					y += (c == '@' ? 20 : lineHeight);
					x = 0;
					lines.emplace_back();
					continue;
				}
				if (treat == ap::ch_HIDE) {
					frame = -1;
				} else if (treat == ap::ch_SPECIAL) {
					if (c == '^') {
						frame = 127 - 32;	// The infinity sign
					} else if (c == '#') {
						hash = true;
						continue;
					} else if (c == '|') {
						pipes++;
						color = -1;
						continue;
					} else if (c == 0xA7) {
						if (next >= 0) {
							spacing = '0' - next;
							i++;
						}
						continue;
					} else if (c == '~') {
						continue;
					}
				}
				std::uint8_t shift = (color >= 0 ? (std::uint8_t)(color - 64)
					: (hash ? (std::uint8_t)HashShift[at % 8] : (std::uint8_t)(PipeColors[pipes % 9] - 64)));
				auto& line = lines.back();
				if (frame >= 0 && c != ' ') {
					line.Letters.push_back({ (std::uint32_t)frame, x, y, shift, (std::int32_t)at });
				}
				x += spacing + (a.monospace ? 0 : (c == ' ' ? space : (frame >= 0 ? width((std::uint32_t)frame) : 1)));
				line.Width = x;
			}
		}

		// Where a line starts for its alignment, on a view `view` wide (STRING::DEFAULT packs it into the position)
		std::int32_t AlignText(std::int32_t a, std::int32_t x, std::int32_t width, std::int32_t view)
		{
			if (a == 0 && x >= 0x10000) return view - (x - 0x10000) - width;
			if (a == 0 && x >= 0x4000) return view / 2 + (x - 0x8000) - width / 2;
			if (a == 2) return x - width / 2;
			if (a == 3) return x - width;
			return x;
		}

		void jjPALCOLOR::Create(void* self) {
			new(self) jjPALCOLOR{};
		}
		void jjPALCOLOR::CreateFromRgb(std::uint8_t red, std::uint8_t green, std::uint8_t blue, void* self) {
			new(self) jjPALCOLOR{red, green, blue};
		}

		std::uint8_t jjPALCOLOR::getHue() {
			float h, s, l;
			RgbToHsl(red, green, blue, h, s, l);
			return ClampChannel(h * 255.0f);
		}
		std::uint8_t jjPALCOLOR::getSat() {
			float h, s, l;
			RgbToHsl(red, green, blue, h, s, l);
			return ClampChannel(s * 255.0f);
		}
		std::uint8_t jjPALCOLOR::getLight() {
			float h, s, l;
			RgbToHsl(red, green, blue, h, s, l);
			return ClampChannel(l * 255.0f);
		}

		void jjPALCOLOR::swizzle(std::uint32_t redc, std::uint32_t greenc, std::uint32_t bluec) {

			std::uint8_t r = red;
			std::uint8_t g = green;
			std::uint8_t b = blue;

			switch (redc) {
				case 1: red = g; break;
				case 2: red = b; break;
			}
			switch (greenc) {
				case 0: green = r; break;
				case 2: green = b; break;
			}
			switch (bluec) {
				case 0: blue = r; break;
				case 1: blue = g; break;
			}
		}
		void jjPALCOLOR::setHSL(std::int32_t hue, std::uint8_t sat, std::uint8_t light) {
			// Hue wraps around the 0..255 range
			HslToRgb((hue & 0xFF) / 255.0f, sat / 255.0f, light / 255.0f, red, green, blue);
		}

		jjPALCOLOR& jjPALCOLOR::operator=(const jjPALCOLOR& other) {

			red = other.red;
			green = other.green;
			blue = other.blue;
			return *this;
		}
		bool jjPALCOLOR::operator==(const jjPALCOLOR& other) {
			return (red == other.red && green == other.green && blue == other.blue);
		}

		jjPAL::jjPAL() : _refCount(1), _palette{} {
		}
		jjPAL::~jjPAL() {
		}

		jjPAL* jjPAL::Create() {
			void* mem = asAllocMem(sizeof(jjPAL));
			return new(mem) jjPAL();
		}

		void jjPAL::AddRef()
		{
			_refCount++;
		}

		void jjPAL::Release()
		{
			if (--_refCount == 0) {
				this->~jjPAL();
				asFreeMem(this);
			}
		}

		jjPAL& jjPAL::operator=(const jjPAL& o) {
			if (this != &o) {
				// Copy only the palette colors, never the reference count
				std::memcpy(_palette, o._palette, sizeof(_palette));
			}
			return *this;
		}

		bool jjPAL::operator==(const jjPAL& o) {
			return (this == &o);
		}

		jjPALCOLOR& jjPAL::getColor(std::uint8_t idx) {
			return _palette[idx];
		}

		const jjPALCOLOR& jjPAL::getConstColor(std::uint8_t idx) const {
			return _palette[idx];
		}

		jjPALCOLOR& jjPAL::setColorEntry(std::uint8_t idx, jjPALCOLOR& value) {
			_palette[idx] = value;
			return _palette[idx];
		}

		void jjPAL::reset() {
			// Restores this palette to the level's original palette (captured at script load)
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			if (owner != nullptr && &owner->jjBackupPalette != this) {
				*this = owner->jjBackupPalette;
			}
		}
		void jjPAL::apply() {
			// Push this palette to the live sprite palette so it affects rendering from the next frame
			std::uint32_t packed[ContentResolver::ColorsPerPalette];
			for (std::int32_t i = 0; i < ContentResolver::ColorsPerPalette; i++) {
				// Palette index 0 is the transparent color; all others are fully opaque
				packed[i] = (std::uint32_t)_palette[i].red
					| ((std::uint32_t)_palette[i].green << 8)
					| ((std::uint32_t)_palette[i].blue << 16)
					| (i == 0 ? 0u : 0xFF000000u);
			}
			ContentResolver::Get().SetSpritePalette(ArrayView<const std::uint32_t>(packed, ContentResolver::ColorsPerPalette));

			// Keep the script-visible current palette (jjPalette) in sync with what was applied
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			if (owner != nullptr && &owner->jjPalette != this) {
				owner->jjPalette = *this;
			}
		}
		bool jjPAL::load(const String& filename) {
			// As JJ2+ 6.6d (st162-st164): Images::ScriptPalette(); a file it can't read changes nothing
			auto stream = OpenScriptFile(filename);
			if (stream == nullptr || !stream->IsValid()) {
				return false;
			}
			std::int64_t size = stream->GetSize();
			if (size <= 0 || size > 256 * 1024 * 1024) {
				return false;
			}
			std::vector<std::uint8_t> data((std::size_t)size);
			if (stream->Read(data.data(), size) != size) {
				return false;
			}
			String ext;
			if (auto dot = filename.findLast('.')) {
				ext = StringUtils::lowercase(filename.suffix(dot.end()));
			}
			std::uint8_t pal[256][3];
			if (!Images::ScriptPalette(data.data(), data.size(), ext.data(), pal)) {
				return false;
			}
			for (std::int32_t i = 0; i < 256; i++) {
				_palette[i].red = pal[i][0];
				_palette[i].green = pal[i][1];
				_palette[i].blue = pal[i][2];
			}
			return true;
		}
		void jjPAL::fill(std::uint8_t red, std::uint8_t green, std::uint8_t blue, float opacity) {
			// Extended: JJ2+ fills the range 0, 255: indices 1..254 (st56)
			fillTint(red, green, blue, 0, 255, opacity);
		}
		void jjPAL::fillTint(std::uint8_t red, std::uint8_t green, std::uint8_t blue, std::uint8_t start, std::uint8_t length, float opacity) {
			PaletteRange(start, length);
			std::uint8_t end = (std::uint8_t)(start + length);
			for (std::int32_t i = start; i < end; i++) {
				_palette[i].red = BlendChannel(_palette[i].red, red, opacity);
				_palette[i].green = BlendChannel(_palette[i].green, green, opacity);
				_palette[i].blue = BlendChannel(_palette[i].blue, blue, opacity);
			}
		}
		void jjPAL::fillFromColor(jjPALCOLOR color, float opacity) {
			fill(color.red, color.green, color.blue, opacity);
		}
		void jjPAL::fillTintFromColor(jjPALCOLOR color, std::uint8_t start, std::uint8_t length, float opacity) {
			fillTint(color.red, color.green, color.blue, start, length, opacity);
		}
		void jjPAL::gradient(std::uint8_t red1, std::uint8_t green1, std::uint8_t blue1, std::uint8_t red2, std::uint8_t green2, std::uint8_t blue2, std::uint8_t start, std::uint8_t length, float opacity, bool inclusive) {
			if (length == 0) {
				return;
			}
			PaletteRange(start, length);
			// Extended: JJ2+'s integer steps (st52): color1 * (n - k) + color2 * k, divided by n (rounded down), where n
			// is the length, or one less when inclusive (the last entry is color2 then)
			std::int32_t n = (inclusive ? (std::int32_t)length - 1 : (std::int32_t)length);
			for (std::int32_t k = 0; k < (std::int32_t)length; k++) {
				std::uint8_t i = (std::uint8_t)(start + k);
				auto step = [n, k](std::int32_t c1, std::int32_t c2) -> std::uint8_t {
					return (std::uint8_t)(n <= 0 ? c1 : (c1 * (n - k) + c2 * k) / n);
				};
				_palette[i].red = BlendChannel(_palette[i].red, step(red1, red2), opacity);
				_palette[i].green = BlendChannel(_palette[i].green, step(green1, green2), opacity);
				_palette[i].blue = BlendChannel(_palette[i].blue, step(blue1, blue2), opacity);
			}
		}
		void jjPAL::gradientFromColor(jjPALCOLOR color1, jjPALCOLOR color2, std::uint8_t start, std::uint8_t length, float opacity, bool inclusive) {
			gradient(color1.red, color1.green, color1.blue, color2.red, color2.green, color2.blue, start, length, opacity, inclusive);
		}
		void jjPAL::copyFrom(std::uint8_t start, std::uint8_t length, std::uint8_t start2, const jjPAL& source, float opacity) {
			// Extended: the destination follows JJ2+'s range rules, the source index wraps around (st54, st55)
			PaletteRange(start, length);
			std::uint8_t end = (std::uint8_t)(start + length);
			for (std::int32_t dst = start; dst < end; dst++) {
				std::uint8_t src = (std::uint8_t)(start2 + (dst - start));
				_palette[dst].red = BlendChannel(_palette[dst].red, source._palette[src].red, opacity);
				_palette[dst].green = BlendChannel(_palette[dst].green, source._palette[src].green, opacity);
				_palette[dst].blue = BlendChannel(_palette[dst].blue, source._palette[src].blue, opacity);
			}
		}
		std::uint8_t jjPAL::findNearestColor(jjPALCOLOR color) {
			// Extended: JJ2+ only looks at 16..255 (st52, st55); the first of equally near colors wins
			std::int32_t bestIndex = 16;
			std::int32_t bestDistance = INT32_MAX;
			for (std::int32_t i = 16; i < 256; i++) {
				std::int32_t dr = (std::int32_t)_palette[i].red - color.red;
				std::int32_t dg = (std::int32_t)_palette[i].green - color.green;
				std::int32_t db = (std::int32_t)_palette[i].blue - color.blue;
				std::int32_t distance = dr * dr + dg * dg + db * db;
				if (distance < bestDistance) {
					bestDistance = distance;
					bestIndex = i;
					if (distance == 0) {
						break;
					}
				}
			}
			return (std::uint8_t)bestIndex;
		}

		jjSTREAM::jjSTREAM() : _refCount(1), _readPos(0) {
		}
		jjSTREAM::~jjSTREAM() {
		}

		jjSTREAM* jjSTREAM::Create() {
			void* mem = asAllocMem(sizeof(jjSTREAM));
			return new(mem) jjSTREAM();
		}
		jjSTREAM* jjSTREAM::CreateFromFile(const String& filename) {
			void* mem = asAllocMem(sizeof(jjSTREAM));
			jjSTREAM* result = new(mem) jjSTREAM();

			// A missing file is not an error - scripts check isEmpty() to tell "no saved data yet" apart from
			// "saved data that happens to be empty", which is how the original's scripts use it. A rejected
			// path is reported the same way, so a script can't probe the filesystem for what exists either.
			if (!IsScriptFileNameSafe(filename)) {
				LOGW("Script tried to read \"{}\", which is outside the game's data directory", filename);
				return result;
			}

			auto s = fs::Open(fs::CombinePath(ContentResolver::Get().GetSourcePath(), filename), FileAccess::Read);
			if (s->IsValid()) {
				std::int64_t size = s->GetSize();
				if (size > 0 && size < std::numeric_limits<std::int32_t>::max()) {
					result->_data.resize_for_overwrite((std::size_t)size);
					// `resize_for_overwrite()` leaves the bytes uninitialized, so the stream is truncated to what
					// was actually read - the reported size is only an upper bound for a file that is being written
					// to concurrently, and the tail would otherwise hand uninitialized heap to the script
					std::int32_t read = s->Read(result->_data.data(), (std::int32_t)size);
					result->_data.truncate(read > 0 ? (std::size_t)read : 0);
				}
			}
			return result;
		}

		void jjSTREAM::AddRef()
		{
			_refCount++;
		}

		void jjSTREAM::Release()
		{
			if (--_refCount == 0) {
				this->~jjSTREAM();
				asFreeMem(this);
			}
		}

		// Assignment operator
		jjSTREAM& jjSTREAM::operator=(const jjSTREAM& o)
		{
			// jjSTREAM is a reference type on the script side, so two handles can name one object and
			// `s = s;` is expressible - the assign() below would then read from storage it has already cleared
			if (&o == this) {
				// Still has to drop the consumed prefix, because that is the one visible effect of assigning
				if (_readPos > 0) {
					_data.erase(_data.begin(), _data.begin() + _readPos);
					_readPos = 0;
				}
				return *this;
			}

			// Copy only the content, not the script proxy class
			_data.assign(o._data.begin() + o._readPos, o._data.end());
			_readPos = 0;
			return *this;
		}

		const std::uint8_t* jjSTREAM::PeekFront(std::uint32_t count) const {
			if (count > getSize()) {
				return nullptr;
			}
			return _data.data() + _readPos;
		}

		bool jjSTREAM::Take(void* target, std::uint32_t count) {
			const std::uint8_t* front = PeekFront(count);
			if (front == nullptr) {
				return false;
			}
			std::memcpy(target, front, count);
			_readPos += count;
			// Reclaim the consumed prefix once it dominates the buffer, so a stream that is written and read
			// in turns doesn't grow without bound
			if (_readPos > 4096 && _readPos * 2 > _data.size()) {
				_data.erase(_data.begin(), _data.begin() + _readPos);
				_readPos = 0;
			}
			return true;
		}

		void jjSTREAM::Append(const void* source, std::uint32_t count) {
			if (count == 0) {
				return;
			}

			// A stream can be appended to itself - `s.write(s)`, `s.push(s)`, `s.get(s, n)`, `s.pop(s)` all
			// reach here with `source` pointing into `_data` - and the resize below moves the buffer, so what
			// is carried across it is the offset rather than the pointer
			std::uintptr_t begin = (std::uintptr_t)_data.data();
			std::uintptr_t at = (std::uintptr_t)source;
			bool selfReferential = (at >= begin && at < begin + _data.size());
			std::size_t sourceOffset = (selfReferential ? (std::size_t)(at - begin) : 0);

			std::size_t offset = _data.size();
			_data.resize_for_overwrite(offset + count);
			std::memcpy(_data.data() + offset, (selfReferential ? _data.data() + sourceOffset : (const std::uint8_t*)source), count);
		}

		std::uint32_t jjSTREAM::getSize() const {
			return (std::uint32_t)(_data.size() - _readPos);
		}

		ArrayView<const std::uint8_t> jjSTREAM::GetData() const {
			return { _data.data() + _readPos, _data.size() - _readPos };
		}
		bool jjSTREAM::isEmpty() const {
			return (getSize() == 0);
		}

		bool jjSTREAM::save(const String& filename) const {
			// Written next to the game's other data, which is where the original puts it, so a script that
			// saves and reloads its own file finds it again - but only there, see IsScriptFileNameSafe()
			if (!IsScriptFileNameSafe(filename)) {
				LOGW("Script tried to write \"{}\", which is outside the game's data directory", filename);
				return false;
			}

			// Extended: only ever an ".asdat" file, as in JJ2+: a level's script must not write anything else
			StringView name = filename;
			if (name.contains('/') || name.contains('\\') || name.contains(':')) {
				return false;
			}
			if (auto dot = name.findLast('.')) {
				name = name.prefix(dot.begin());
			}
			auto s = fs::Open(fs::CombinePath(ContentResolver::Get().GetSourcePath(), String(name + ".asdat"_s)), FileAccess::Write);
			if (!s->IsValid()) {
				return false;
			}
			std::uint32_t size = getSize();
			if (size > 0) {
				s->Write(_data.data() + _readPos, size);
			}
			return true;
		}

		void jjSTREAM::clear() {
			_data.clear();
			_readPos = 0;
		}

		bool jjSTREAM::discard(std::uint32_t count) {
			if (count > getSize()) {
				return false;
			}
			_readPos += count;
			return true;
		}

		bool jjSTREAM::write(const String& value) {
			// Raw bytes, no length prefix - this is the text-friendly counterpart to push(String)
			Append(value.data(), (std::uint32_t)value.size());
			return true;
		}
		bool jjSTREAM::write(const jjSTREAM& value) {
			Append(value._data.data() + value._readPos, value.getSize());
			return true;
		}
		bool jjSTREAM::get(String& value, std::uint32_t count) {
			const std::uint8_t* front = PeekFront(count);
			if (front == nullptr) {
				return false;
			}
			value = String((const char*)front, count);
			_readPos += count;
			return true;
		}
		bool jjSTREAM::get(jjSTREAM& value, std::uint32_t count) {
			const std::uint8_t* front = PeekFront(count);
			if (front == nullptr) {
				return false;
			}
			value.Append(front, count);
			_readPos += count;
			return true;
		}
		bool jjSTREAM::getLine(String& value, const String& delim) {
			std::uint32_t size = getSize();
			if (size == 0 || delim.empty()) {
				return false;
			}

			const std::uint8_t* front = _data.data() + _readPos;
			StringView remaining((const char*)front, size);
			StringView found = remaining.find(delim);
			if (found == nullptr) {
				// No delimiter left, so the remainder is the last line
				value = String((const char*)front, size);
				_readPos += size;
				return true;
			}

			std::uint32_t lineLength = (std::uint32_t)(found.data() - (const char*)front);
			value = String((const char*)front, lineLength);
			// The delimiter itself is consumed but not returned
			_readPos += lineLength + (std::uint32_t)delim.size();
			return true;
		}

		bool jjSTREAM::push(bool value) {
			std::uint8_t raw = (value ? 1 : 0);
			return PushValue(raw);
		}
		bool jjSTREAM::push(std::uint8_t value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(std::int8_t value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(std::uint16_t value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(std::int16_t value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(std::uint32_t value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(std::int32_t value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(std::uint64_t value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(std::int64_t value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(float value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(double value) {
			return PushValue(value);
		}
		bool jjSTREAM::push(const String& value) {
			// Length-prefixed, so pop(String) can recover it without a delimiter
			std::uint32_t length = (std::uint32_t)value.size();
			PushValue(length);
			Append(value.data(), length);
			return true;
		}
		bool jjSTREAM::push(const jjSTREAM& value) {
			return write(value);
		}

		bool jjSTREAM::pop(bool& value) {
			std::uint8_t raw;
			if (!PopValue(raw)) {
				return false;
			}
			value = (raw != 0);
			return true;
		}
		bool jjSTREAM::pop(std::uint8_t& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(std::int8_t& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(std::uint16_t& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(std::int16_t& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(std::uint32_t& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(std::int32_t& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(std::uint64_t& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(std::int64_t& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(float& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(double& value) {
			return PopValue(value);
		}
		bool jjSTREAM::pop(String& value) {
			// The length prefix is validated before it is consumed, so a truncated payload leaves the stream
			// exactly where it was. Reading it first and rolling back afterwards cannot work: `Take()` may
			// compact the buffer and reset `_readPos` to 0 during that read, and the rollback then underflows
			// the unsigned position to ~4 GB instead of pointing at the length again.
			std::uint32_t length;
			const std::uint8_t* front = PeekFront(sizeof(length));
			if (front == nullptr) {
				return false;
			}
			std::memcpy(&length, front, sizeof(length));

			// `PeekFront()` above proved there are at least `sizeof(length)` bytes left, so this cannot underflow
			if (length > getSize() - sizeof(length)) {
				// Truncated or not written by push(String)
				return false;
			}

			_readPos += sizeof(length);
			return get(value, length);
		}
		bool jjSTREAM::pop(jjSTREAM& value) {
			return get(value, getSize());
		}

		jjRNG::jjRNG(std::uint64_t seed) : _refCount(1), _random(seed) {
		}
		jjRNG::~jjRNG() {
		}
		jjRNG* jjRNG::Create(std::uint64_t seed) {
			void* mem = asAllocMem(sizeof(jjRNG));
			return new(mem) jjRNG(seed);
		}
		void jjRNG::AddRef() {
			_refCount++;
		}
		void jjRNG::Release() {
			if (--_refCount == 0) {
				this->~jjRNG();
				asFreeMem(this);
			}
		}
		std::uint64_t jjRNG::operator()() {
			return _random();
		}
		jjRNG& jjRNG::operator=(const jjRNG& o) {
			_random = o._random;
			return *this;
		}
		bool jjRNG::operator==(const jjRNG& o) const {
			return (_random == o._random);
		}
		void jjRNG::seed(std::uint64_t value) {
			_random.seed(value);
		}
		void jjRNG::discard(std::uint64_t count) {
			_random.discard(count);
		}

		jjBEHAVIOR* jjBEHAVIOR::Create(jjBEHAVIOR* self) {
			return new(self) jjBEHAVIOR{};
		}
		jjBEHAVIOR* jjBEHAVIOR::CreateFromBehavior(const std::uint32_t& behavior, jjBEHAVIOR* self) {
			// Extended: declared `const BEHAVIOR::Behavior &in` (as in JJ2+): it gets the value's address, which was read
			// as the value (st57: jjBEHAVIOR(BEHAVIOR::BULLET) != BEHAVIOR::BULLET)
			auto* result = new(self) jjBEHAVIOR{};
			result->behaviorId = behavior;
			return result;
		}
		void jjBEHAVIOR::Destroy(jjBEHAVIOR* self) {
			self->~jjBEHAVIOR();
		}

		jjBEHAVIOR::~jjBEHAVIOR() {
			if (function != nullptr) {
				function->Release();
			}
			if (object != nullptr) {
				object->Release();
			}
		}

		jjBEHAVIOR::jjBEHAVIOR(const jjBEHAVIOR& other)
			: behaviorId(other.behaviorId), function(other.function), object(other.object) {
			if (function != nullptr) {
				function->AddRef();
			}
			if (object != nullptr) {
				object->AddRef();
			}
		}

		jjBEHAVIOR& jjBEHAVIOR::operator=(const jjBEHAVIOR& other) {
			if (this != &other) {
				if (other.function != nullptr) {
					other.function->AddRef();
				}
				if (other.object != nullptr) {
					other.object->AddRef();
				}
				if (function != nullptr) {
					function->Release();
				}
				if (object != nullptr) {
					object->Release();
				}
				behaviorId = other.behaviorId;
				function = other.function;
				object = other.object;
			}
			return *this;
		}
		jjBEHAVIOR& jjBEHAVIOR::operator=(std::uint32_t other) {
			if (function != nullptr) {
				function->Release();
				function = nullptr;
			}
			if (object != nullptr) {
				object->Release();
				object = nullptr;
			}
			behaviorId = other;
			return *this;
		}
		jjBEHAVIOR& jjBEHAVIOR::operator=(asIScriptFunction* other) {
			if (other != nullptr) {
				other->AddRef();
			}
			if (function != nullptr) {
				function->Release();
			}
			if (object != nullptr) {
				object->Release();
				object = nullptr;
			}
			function = other;
			behaviorId = 0;
			return *this;
		}
		jjBEHAVIOR& jjBEHAVIOR::operator=(asIScriptObject* other) {
			if (other != nullptr) {
				other->AddRef();
			}
			if (object != nullptr) {
				object->Release();
			}
			if (function != nullptr) {
				function->Release();
				function = nullptr;
			}
			object = other;
			behaviorId = 0;
			return *this;
		}
		bool jjBEHAVIOR::operator==(const jjBEHAVIOR& other) const {
			return (behaviorId == other.behaviorId && function == other.function && object == other.object);
		}
		bool jjBEHAVIOR::operator==(std::uint32_t other) const {
			return (function == nullptr && object == nullptr && behaviorId == other);
		}
		bool jjBEHAVIOR::operator==(const asIScriptFunction* other) const {
			return (function == other);
		}
		jjBEHAVIOR::operator std::uint32_t() {
			return behaviorId;
		}
		jjBEHAVIOR::operator asIScriptFunction* () {
			return function;
		}
		jjBEHAVIOR::operator asIScriptObject* () {
			return object;
		}
		asIScriptFunction* jjBEHAVIOR::CastToFunction() const {
			if (function != nullptr) {
				function->AddRef();
			}
			return function;
		}
		asIScriptObject* jjBEHAVIOR::CastToObject() const {
			if (object != nullptr) {
				object->AddRef();
			}
			return object;
		}

		jjANIMFRAME::jjANIMFRAME() : _refCount(1) {
		}
		jjANIMFRAME::~jjANIMFRAME() {
		}

		void jjANIMFRAME::AddRef()
		{
			_refCount++;
		}

		void jjANIMFRAME::Release()
		{
			if (--_refCount == 0) {
				this->~jjANIMFRAME();
				asFreeMem(this);
			}
		}

		// Assignment operator
		jjANIMFRAME& jjANIMFRAME::operator=(const jjANIMFRAME& o)
		{
			if (this != &o) {
				// The picture as well; the handle to this row stays
				hotSpotX = o.hotSpotX; hotSpotY = o.hotSpotY;
				coldSpotX = o.coldSpotX; coldSpotY = o.coldSpotY;
				gunSpotX = o.gunSpotX; gunSpotY = o.gunSpotY;
				width = o.width; height = o.height;
				Transparent = o.Transparent;
				_source = o._source;
				_imageAddr = o._imageAddr;
				_pixels = o._pixels;
				Version++;
			}
			return *this;
		}

		void jjANIMFRAME::SetSource(const std::shared_ptr<Compatibility::JJ2Block>& images, std::int32_t imageAddr, std::int16_t newWidth, std::int16_t newHeight)
		{
			_source = images;
			_imageAddr = imageAddr;
			_pixels.clear();
			width = newWidth;
			height = newHeight;
			// The header's first number has the translucency in its top bit
			images->SeekTo(imageAddr);
			Transparent = (width > 0 && height > 0 && (images->ReadUInt16() & 0x8000) != 0);
			Version++;
		}

		void jjANIMFRAME::SetPixels(std::vector<std::uint8_t>&& pixels, std::int32_t newWidth, std::int32_t newHeight)
		{
			_source = nullptr;
			_pixels = std::move(pixels);
			width = (std::int16_t)newWidth;
			height = (std::int16_t)newHeight;
			Version++;
		}

		const std::vector<std::uint8_t>& jjANIMFRAME::GetPixels() const
		{
			std::int32_t total = width * height;
			if (_source != nullptr) {
				// The RLE of JJ2Anims::Convert
				_pixels.assign(total, 0);
				_source->SeekTo(_imageAddr + 4);
				std::int32_t read = 0;
				bool lastEmpty = true;
				while (read < total && !_source->ReachedEndOfStream()) {
					std::uint8_t op = _source->ReadByte();
					if (op < 0x80) {
						read += op;
					} else if (op == 0x80) {
						std::int32_t left = width - read % width;
						if (read % width == 0 && !lastEmpty) {
							left = 0;
						}
						read += left;
					} else {
						std::int32_t n = std::min<std::int32_t>(op & 0x7F, total - read);
						for (std::int32_t i = 0; i < n; i++) {
							_pixels[read + i] = _source->ReadByte();
						}
						_source->DiscardBytes((op & 0x7F) - n);
						read += (op & 0x7F);
					}
					lastEmpty = (op == 0x80);
				}
				_source = nullptr;
			}
			if ((std::int32_t)_pixels.size() != total) {
				_pixels.resize(total, 0);
			}
			return _pixels;
		}

		jjANIMFRAME* jjANIMFRAME::get_jjAnimFrames(std::uint32_t index) {
			auto* frame = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable().GetFrame(index);
			if (frame == nullptr) {
				// JJ2 has more room than frames: an empty one that is nobody's
				void* mem = asAllocMem(sizeof(jjANIMFRAME));
				return new(mem) jjANIMFRAME();
			}
			frame->AddRef();
			return frame;
		}

		bool jjANIMFRAME::get_transparent() const {
			return Transparent;
		}
		bool jjANIMFRAME::set_transparent(bool value) {
			Transparent = value;
			return value;
		}
		bool jjANIMFRAME::doesCollideBox(std::int32_t xPos, std::int32_t yPos, std::int32_t direction, std::int32_t l2, std::int32_t t2, std::int32_t r2, std::int32_t b2, bool always) const {
			// Extended: the frame against a box taken as solid throughout
			if (width <= 0 || height <= 0) {
				return false;
			}
			const bool fx = IsFlippedX(direction), fy = IsFlippedY(direction);
			const std::int32_t l1 = (fx ? xPos - hotSpotX - width : xPos + hotSpotX), t1 = (fy ? yPos - hotSpotY - height : yPos + hotSpotY);
			const std::int32_t l = std::max(l1, l2), t = std::max(t1, t2);
			const std::int32_t r = std::min<std::int32_t>(l1 + width, r2), b = std::min<std::int32_t>(t1 + height, b2);
			const auto& p1 = GetPixels();
			std::int32_t needed = (always ? 1 : 8);
			for (std::int32_t y = t; y < b; y++) {
				const std::int32_t row1 = (fy ? height - 1 - (y - t1) : y - t1) * width;
				for (std::int32_t x = l; x < r; x++) {
					if (p1[row1 + (fx ? width - 1 - (x - l1) : x - l1)] != 0 && --needed == 0) {
						return true;
					}
				}
			}
			return false;
		}
		bool jjANIMFRAME::doesCollide(std::int32_t xPos, std::int32_t yPos, std::int32_t direction, const jjANIMFRAME* frame2, std::int32_t xPos2, std::int32_t yPos2, std::int32_t direction2, bool always) const {
			if (frame2 == nullptr || width <= 0 || height <= 0 || frame2->width <= 0 || frame2->height <= 0) {
				return false;
			}
			const bool fx1 = IsFlippedX(direction), fy1 = IsFlippedY(direction), fx2 = IsFlippedX(direction2), fy2 = IsFlippedY(direction2);
			const std::int32_t l1 = (fx1 ? xPos - hotSpotX - width : xPos + hotSpotX), t1 = (fy1 ? yPos - hotSpotY - height : yPos + hotSpotY);
			const std::int32_t l2 = (fx2 ? xPos2 - frame2->hotSpotX - frame2->width : xPos2 + frame2->hotSpotX);
			const std::int32_t t2 = (fy2 ? yPos2 - frame2->hotSpotY - frame2->height : yPos2 + frame2->hotSpotY);
			const std::int32_t l = std::max(l1, l2), t = std::max(t1, t2);
			const std::int32_t r = std::min<std::int32_t>(l1 + width, l2 + frame2->width), b = std::min<std::int32_t>(t1 + height, t2 + frame2->height);
			if (l >= r || t >= b) {
				return false;
			}
			const auto& p1 = GetPixels();
			const auto& p2 = frame2->GetPixels();
			// One common pixel for bullets, about eight for everything else
			std::int32_t needed = (always ? 1 : 8);
			for (std::int32_t y = t; y < b; y++) {
				const std::int32_t row1 = (fy1 ? height - 1 - (y - t1) : y - t1) * width;
				const std::int32_t row2 = (fy2 ? frame2->height - 1 - (y - t2) : y - t2) * frame2->width;
				for (std::int32_t x = l; x < r; x++) {
					if (p1[row1 + (fx1 ? width - 1 - (x - l1) : x - l1)] != 0 && p2[row2 + (fx2 ? frame2->width - 1 - (x - l2) : x - l2)] != 0 && --needed == 0) {
						return true;
					}
				}
			}
			return false;
		}

		jjANIMATION::jjANIMATION(std::uint32_t index) : _refCount(1), _index(index) {
		}
		jjANIMATION::~jjANIMATION() {
		}

		void jjANIMATION::AddRef()
		{
			_refCount++;
		}

		void jjANIMATION::Release()
		{
			if (--_refCount == 0) {
				this->~jjANIMATION();
				asFreeMem(this);
			}
		}

		// Assignment operator
		jjANIMATION& jjANIMATION::operator=(const jjANIMATION& o)
		{
			frameCount = o.frameCount;
			fps = o.fps;
			FirstFrame = o.FirstFrame;
			return *this;
		}

		bool jjANIMATION::save(const String& filename, const jjPAL& palette) const {
			return saveAs(filename, 0, palette);
		}
		bool jjANIMATION::saveAs(const String& filename, std::int32_t format, const jjPAL& palette) const {
			// The frames side by side by their hot spots, as JJ2+ (a GIF; Extended: any IMAGE::Format)
			std::uint32_t w, h;
			std::vector<std::vector<std::uint8_t>> frames;
			std::int16_t fps;
			if (!ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable().FramesForSave(_index, w, h, frames, fps)) {
				return false;
			}
			std::uint8_t pal[256][3];
			PaletteColors(palette, pal);
			Images::Frames f = { w, h, &frames, pal, fps };
			return SaveScriptPicture(filename, format, f);
		}
		bool jjANIMATION::load(const String& filename, std::int32_t hotSpotX, std::int32_t hotSpotY, std::int32_t coldSpotYOffset, std::int32_t firstFrameToOverwrite) {
			// JJ2+: a GIF's frames (Extended: any picture file's, colours to the nearest of the palette)
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			Images::Animation an;
			if (!ReadScriptPicture(filename, an)) {
				return false;
			}
			std::uint8_t pal[256][3];
			PaletteColors(owner->GetScriptPalette(), pal);
			std::vector<std::vector<std::uint8_t>> frames;
			std::vector<std::pair<std::uint32_t, std::uint32_t>> sizes;
			for (const auto& img : an.Frames) {
				frames.push_back(Images::ToIndices(img, 1, [&](std::uint8_t r, std::uint8_t g, std::uint8_t b) { return NearestColor(pal, r, g, b); }));
				sizes.emplace_back(img.W, img.H);
			}
			return owner->GetAnimTable().LoadFrames(_index, frames, sizes, hotSpotX, hotSpotY, coldSpotYOffset, firstFrameToOverwrite, an.Fps());
		}

		void jjTILE::AddRef()
		{
			_refCount++;
		}
		void jjTILE::Release()
		{
			if (--_refCount == 0) {
				this->~jjTILE();
				asFreeMem(this);
			}
		}
		std::uint8_t jjTILE::get_fps() const {
			return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTileFps(tileID);
		}
		std::uint8_t jjTILE::set_fps(std::uint8_t value) {
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->SetTileFps(tileID, value);
			return value;
		}
		CScriptArray* jjTILE::getFrames() const {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			SmallVector<std::uint16_t, 0> frames;
			owner->GetTileFrames(tileID, frames);
			asITypeInfo* arrayType = owner->GetEngine()->GetTypeInfoByDecl("array<uint16>");
			CScriptArray* arr = CScriptArray::Create(arrayType, (std::uint32_t)frames.size());
			for (std::size_t i = 0; i < frames.size(); i++) {
				arr->SetValue((std::uint32_t)i, &frames[i]);
			}
			return arr;
		}
		bool jjTILE::setFrames(const CScriptArray& frames, bool pingPong, std::uint16_t wait, std::uint16_t randomWait, std::uint16_t pingPongWait) {
			SmallVector<std::uint16_t, 0> list;
			for (std::uint32_t i = 0; i < frames.GetSize(); i++) {
				list.push_back(*(const std::uint16_t*)frames.At(i));
			}
			return ScriptLoader::FromActiveContext<LevelScriptLoader>()->SetTileFrames(tileID, list, pingPong, wait, randomWait, pingPongWait);
		}
		jjTILE* jjTILE::get_jjTiles(std::uint16_t id) {
			if (!ScriptLoader::FromActiveContext<LevelScriptLoader>()->IsValidTile(id)) {
				return nullptr;
			}
			void* mem = asAllocMem(sizeof(jjTILE));
			return new(mem) jjTILE(id);
		}
		jjTILE* jjTILE::get_jjAnimatedTiles(std::uint16_t id) {
			return get_jjTiles((std::uint16_t)(id | 0x8000));
		}

		jjHELPPARAGRAPH* jjHELPPARAGRAPH::CreateWithFrame(const String& text, jjANIMFRAME* image, std::uint32_t position, std::uint32_t textSize, std::uint32_t textAlignment) {
			void* mem = asAllocMem(sizeof(jjHELPPARAGRAPH));
			auto* p = new(mem) jjHELPPARAGRAPH();
			p->text = text;
			p->frame = image;	// (the handle passed in is ours to keep)
			p->position = position;
			p->textSize = textSize;
			p->textAlignment = textAlignment;
			return p;
		}
		jjHELPPARAGRAPH* jjHELPPARAGRAPH::CreateWithAnimation(const String& text, jjANIMATION* image, std::uint32_t position, std::uint32_t textSize, std::uint32_t textAlignment) {
			void* mem = asAllocMem(sizeof(jjHELPPARAGRAPH));
			auto* p = new(mem) jjHELPPARAGRAPH();
			p->text = text;
			p->animation = image;
			p->position = position;
			p->textSize = textSize;
			p->textAlignment = textAlignment;
			return p;
		}
		jjHELPPARAGRAPH::~jjHELPPARAGRAPH() {
			if (frame != nullptr) {
				frame->Release();
			}
			if (animation != nullptr) {
				animation->Release();
			}
		}
		void jjHELPPARAGRAPH::AddRef() {
			++_refCount;
		}
		void jjHELPPARAGRAPH::Release() {
			if (--_refCount == 0) {
				this->~jjHELPPARAGRAPH();
				asFreeMem(this);
			}
		}

		jjHELPPAGE* jjHELPPAGE::Create(const CScriptArray& list, const String& tags, const String& title) {
			void* mem = asAllocMem(sizeof(jjHELPPAGE));
			auto* page = new(mem) jjHELPPAGE();
			for (std::uint32_t i = 0; i < list.GetSize(); i++) {
				if (auto* p = *(jjHELPPARAGRAPH* const*)list.At(i)) {
					p->AddRef();
					page->paragraphs.push_back(p);
				}
			}
			page->tags = tags;
			// (an empty title stands for the first paragraph's text)
			page->title = (title.empty() && !page->paragraphs.empty() ? page->paragraphs[0]->text : title);
			return page;
		}
		jjHELPPAGE::~jjHELPPAGE() {
			for (auto* p : paragraphs) {
				p->Release();
			}
		}
		void jjHELPPAGE::AddRef() {
			++_refCount;
		}
		void jjHELPPAGE::Release() {
			if (--_refCount == 0) {
				this->~jjHELPPAGE();
				asFreeMem(this);
			}
		}

		// Extended's own default page for a game mode (JJ2+'s defaults are its own text): tags as JJ2+ tags its
		// game mode pages
		static jjHELPPAGE* MakeDefaultHelpPage(std::int32_t gameMode, std::int32_t customMode) {
			struct Mode { std::int32_t Custom; const char* Tag; const char* Title; const char* Text; };
			static const Mode Customs[] = {
				{ 1, "rt", "Roast Tag", "Roast the player who is \"it\" to become it yourself; only roasts as it score." },
				{ 2, "lrs", "Last Rabbit Standing", "Everyone starts with a few lives. Lose them all and you are out; the last one left wins." },
				{ 3, "xlrs", "Extended Last Rabbit Standing", "Last Rabbit Standing, but roasting other players wins back lives." },
				{ 4, "pest", "Pestilence", "Roasted players turn into frogs that spread the plague; stay a rabbit the longest." },
				{ 11, "tb", "Team Battle", "Two teams roast each other; every roast counts for the team." },
				{ 12, "jb", "Jailbreak", "Roasted players go to the other team's jail; free them by touching the jail, and jail the whole other team to win." },
				{ 13, "dctf", "Domination Capture the Flag", "Capture the flag, but holding the flag base counts as well." },
				{ 14, "fr", "Flag Run", "Carry the flag to the goal for your team." },
				{ 15, "tlrs", "Team Last Rabbit Standing", "Last Rabbit Standing with teams: the last team with a rabbit left wins." },
				{ 16, "dom", "Domination", "Hold the control points for your team; the longer you hold them, the more you score." },
				{ 17, "head", "Head Hunters", "Roasted players drop heads; pick them up and bring them in to score." },
			};
			const char* tag = "sp";
			const char* title = "Single Player";
			const char* text = "Find the exit at the end of the level. Gems and coins score points, carrots heal, and the weapons' ammo makes your blaster stronger.";
			switch (gameMode) {
				case GM_COOP: title = "Cooperative"; text = "Play the level together: find the exit at the end of it. Players roasted come back at the last checkpoint."; break;
				case GM_BATTLE: tag = "battle"; title = "Battle"; text = "Roast the other players. Each roast scores a point; the first to the score limit wins."; break;
				case GM_CTF: tag = "ctf"; title = "Capture the Flag"; text = "Take the other team's flag to your own base while your flag is at home to score for your team."; break;
				case GM_TREASURE: tag = "treasure"; title = "Treasure Hunt"; text = "Collect the gems, then reach the exit with enough of them. Roasted players drop the gems they carry."; break;
				case GM_RACE: tag = "race"; title = "Race"; text = "Run the course: pass every checkpoint and cross the line; the most laps wins."; break;
			}
			for (const Mode& m : Customs) {
				if (m.Custom == customMode) {
					tag = m.Tag; title = m.Title; text = m.Text;
				}
			}

			void* mem = asAllocMem(sizeof(jjHELPPAGE));
			auto* page = new(mem) jjHELPPAGE();
			page->paragraphs.push_back(jjHELPPARAGRAPH::CreateWithFrame(title, nullptr, 0, 2, 2));
			page->paragraphs.push_back(jjHELPPARAGRAPH::CreateWithFrame(text, nullptr, 0, 1, 1));
			page->tags = String("gamemode "_s + tag);
			page->title = title;
			return page;
		}

		jjANIMATION* jjANIMATION::get_jjAnimations(std::uint32_t index) {
			auto* anim = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable().GetAnim(index);
			if (anim == nullptr) {
				void* mem = asAllocMem(sizeof(jjANIMATION));
				return new(mem) jjANIMATION(index);
			}
			anim->AddRef();
			return anim;
		}

		std::uint32_t jjANIMATION::get_firstFrame() const {
			return FirstFrame;
		}
		std::uint32_t jjANIMATION::set_firstFrame(std::uint32_t index) {
			FirstFrame = index;
			return index;
		}

		std::uint32_t jjANIMATION::getAnimFirstFrame() {
			return FirstFrame;
		}

		jjANIMSET::jjANIMSET(std::uint32_t index) : _refCount(1), _index(index) {
		}
		jjANIMSET::~jjANIMSET() {
		}

		void jjANIMSET::AddRef()
		{
			_refCount++;
		}

		void jjANIMSET::Release()
		{
			if (--_refCount == 0) {
				this->~jjANIMSET();
				asFreeMem(this);
			}
		}

		jjANIMSET* jjANIMSET::get_jjAnimSets(std::uint32_t index) {
			void* mem = asAllocMem(sizeof(jjANIMSET));
			return new(mem) jjANIMSET(index);
		}

		std::uint32_t jjANIMSET::get_firstAnim() const {
			return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable().GetFirstAnim(_index);
		}
		std::uint32_t jjANIMSET::set_firstAnim(std::uint32_t value) {
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable().SetFirstAnim(_index, value);
			return value;
		}

		std::uint32_t jjANIMSET::convertAnimSetToUint() {
			return get_firstAnim();
		}

		jjANIMSET* jjANIMSET::loadFromPixelMap(const jjPIXELMAP& spriteSheet, std::uint32_t frameWidth, std::uint32_t frameHeight, std::uint32_t frameSpacingX, std::uint32_t frameSpacingY, std::uint32_t startX, std::uint32_t startY, const CScriptArray& coldSpotYOffsets, std::int32_t firstAnimToOverwrite, std::int32_t firstFrameToOverwrite) {
			std::vector<std::int32_t> offsets;
			for (std::uint32_t i = 0; i < coldSpotYOffsets.GetSize(); i++) {
				offsets.push_back(*(const std::int32_t*)coldSpotYOffsets.At(i));
			}
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable().LoadSheet(_index, spriteSheet.GetPixels(), (std::int32_t)spriteSheet.width, (std::int32_t)spriteSheet.height,
				(std::int32_t)frameWidth, (std::int32_t)frameHeight, (std::int32_t)frameSpacingX, (std::int32_t)frameSpacingY, (std::int32_t)startX, (std::int32_t)startY, offsets, firstAnimToOverwrite, firstFrameToOverwrite);
			AddRef();
			return this;
		}
		jjANIMSET* jjANIMSET::load(std::uint32_t fileSetID, const String& filename, std::int32_t firstAnimToOverwrite, std::int32_t firstFrameToOverwrite) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			if (!owner->GetAnimTable().Load(_index, fileSetID, filename, firstAnimToOverwrite, firstFrameToOverwrite)) {
				LOGW("jjANIMSET::load: cannot load set {} of \"{}\"", fileSetID, filename);
			}
			AddRef();	// the returned handle is released by the script
			return this;
		}
		jjANIMSET* jjANIMSET::allocate(const CScriptArray& frameCounts) {
			std::vector<std::uint32_t> counts;
			for (std::uint32_t i = 0; i < frameCounts.GetSize(); i++) {
				counts.push_back(*(const std::uint32_t*)frameCounts.At(i));
			}
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable().Allocate(_index, counts);
			AddRef();
			return this;
		}

		jjCANVAS::jjCANVAS(UI::HUD* hud, const Rectf& view)
			: Hud(hud), View(view)
		{
		}

		void jjCANVAS::DrawPixel(std::int32_t xPixel, int32_t yPixel, std::uint8_t color, std::uint32_t mode, std::uint8_t param) {
			Colorf c = PaletteIndexToColor(color, SpriteModeToAlpha(mode, param));
			Hud->DrawSolid(Vector2f((float)xPixel, (float)yPixel), UI::HUD::MainLayer, Vector2f(1.0f, 1.0f), c,
				mode == spriteType_BLENDLIGHTEN);
		}
		void jjCANVAS::DrawRectangle(std::int32_t xPixel, int32_t yPixel, int32_t width, int32_t height, std::uint8_t color, std::uint32_t mode, std::uint8_t param) {
			Colorf c = PaletteIndexToColor(color, SpriteModeToAlpha(mode, param));
			Hud->DrawSolid(Vector2f((float)xPixel, (float)yPixel), UI::HUD::MainLayer, Vector2f((float)width, (float)height), c,
				mode == spriteType_BLENDLIGHTEN);
		}
		void jjCANVAS::DrawSprite(std::int32_t xPixel, int32_t yPixel, int32_t setID, std::uint8_t animation, std::uint8_t frame, int8_t direction, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			DrawSpriteFrame(Hud, UI::HUD::MainLayer, owner->ResolveSpriteGraphic(setID, animation, frame), 0,
				(float)xPixel, (float)yPixel, direction, 1.0f, 1.0f, 0, mode, param);
		}
		void jjCANVAS::DrawCurFrameSprite(std::int32_t xPixel, int32_t yPixel, std::uint32_t sprite, int8_t direction, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			std::int32_t frame = 0;
			auto* base = ResolveCurFrame(owner, sprite, frame);
			DrawSpriteFrame(Hud, UI::HUD::MainLayer, base, frame,
				(float)xPixel, (float)yPixel, direction, 1.0f, 1.0f, 0, mode, param);
		}
		void jjCANVAS::DrawResizedSprite(std::int32_t xPixel, int32_t yPixel, int32_t setID, std::uint8_t animation, std::uint8_t frame, float xScale, float yScale, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			DrawSpriteFrame(Hud, UI::HUD::MainLayer, owner->ResolveSpriteGraphic(setID, animation, frame), 0,
				(float)xPixel, (float)yPixel, 1, xScale, yScale, 0, mode, param);
		}
		void jjCANVAS::DrawResizedCurFrameSprite(std::int32_t xPixel, int32_t yPixel, std::uint32_t sprite, float xScale, float yScale, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			std::int32_t frame = 0;
			auto* base = ResolveCurFrame(owner, sprite, frame);
			DrawSpriteFrame(Hud, UI::HUD::MainLayer, base, frame,
				(float)xPixel, (float)yPixel, 1, xScale, yScale, 0, mode, param);
		}
		void jjCANVAS::DrawTransformedSprite(std::int32_t xPixel, int32_t yPixel, int32_t setID, std::uint8_t animation, std::uint8_t frame, int32_t angle, float xScale, float yScale, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			DrawSpriteFrame(Hud, UI::HUD::MainLayer, owner->ResolveSpriteGraphic(setID, animation, frame), 0,
				(float)xPixel, (float)yPixel, 1, xScale, yScale, angle, mode, param);
		}
		void jjCANVAS::DrawTransformedCurFrameSprite(std::int32_t xPixel, int32_t yPixel, std::uint32_t sprite, int32_t angle, float xScale, float yScale, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			std::int32_t frame = 0;
			auto* base = ResolveCurFrame(owner, sprite, frame);
			DrawSpriteFrame(Hud, UI::HUD::MainLayer, base, frame,
				(float)xPixel, (float)yPixel, 1, xScale, yScale, angle, mode, param);
		}
		void jjCANVAS::DrawSwingingVine(std::int32_t xPixel, int32_t yPixel, std::uint32_t sprite, int32_t length, int32_t curvature, std::uint32_t mode, std::uint8_t param) {
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->DrawScriptVine(this, (float)xPixel, (float)yPixel, sprite, length, curvature, mode, param, 4);
		}

		// Extended: a tile (JJ2's number, flips and animated tiles included) or one of its quarters, at the position
		void jjCANVAS::ExternalDrawTile(std::int32_t xPixel, int32_t yPixel, std::uint16_t tile, std::uint32_t tileQuadrant) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			Texture* texture; Vector4f texCoords; Vector2f size; bool indexed;
			if (owner->ResolveJJ2TileGraphic(tile, tileQuadrant, texture, texCoords, size, indexed)) {
				Hud->DrawTexture(*texture, Vector2f((float)xPixel, (float)yPixel), UI::HUD::MainLayer, size, texCoords, Colorf::White,
					false, 0.0f, indexed ? 0 : -1);
			}
		}
		// Extended: JJ2+'s own letters (the fonts of set 46 by size, or a script's animation), as the Rust port draws them
		void jjCANVAS::DrawTextBasicSize(std::int32_t xPixel, int32_t yPixel, const String& text, std::uint32_t size, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			owner->DrawScriptTextByMode(this, (float)xPixel, (float)yPixel, text, owner->GetFontFirstFrame(size), mode, param, 4, 4, -1);
		}
		void jjCANVAS::DrawTextExtSize(std::int32_t xPixel, int32_t yPixel, const String& text, std::uint32_t size, const jjTEXTAPPEARANCE& appearance, std::uint8_t param1, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			owner->DrawScriptText(this, (float)xPixel, (float)yPixel, text, owner->GetFontFirstFrame(size), appearance, param1, mode, param, 4, 4, -1);
		}

		void jjCANVAS::drawString(std::int32_t xPixel, std::int32_t yPixel, const String& text, const jjANIMATION& animation, std::uint32_t mode, std::uint8_t param) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			owner->DrawScriptTextByMode(this, (float)xPixel, (float)yPixel, text, animation.FirstFrame, mode, param, 4, 4, -1);
		}

		void jjCANVAS::drawStringEx(std::int32_t xPixel, std::int32_t yPixel, const String& text, const jjANIMATION& animation, const jjTEXTAPPEARANCE& appearance, std::uint8_t param1, std::uint32_t spriteMode, std::uint8_t param2) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			owner->DrawScriptText(this, (float)xPixel, (float)yPixel, text, animation.FirstFrame, appearance, param1, spriteMode, param2, 4, 4, -1);
		}

		void jjCANVAS::jjDrawString(float xPixel, float yPixel, const String& text, const jjANIMATION& animation, std::uint32_t mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			owner->DrawScriptTextByMode(nullptr, xPixel, yPixel, text, animation.FirstFrame, mode, param, layerZ, layerXY, playerID);
		}

		void jjCANVAS::jjDrawStringEx(float xPixel, float yPixel, const String& text, const jjANIMATION& animation, const jjTEXTAPPEARANCE& appearance, std::uint8_t param1, std::uint32_t spriteMode, std::uint8_t param2, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			owner->DrawScriptText(nullptr, xPixel, yPixel, text, animation.FirstFrame, appearance, param1, spriteMode, param2, layerZ, layerXY, playerID);
		}

		int jjCANVAS::jjGetStringWidth(const String& text, const jjANIMATION& animation, const jjTEXTAPPEARANCE& style) {
			return MeasureText(ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable(), animation.FirstFrame, text, style);
		}

		// Extended: not logged as unimplemented, jjObjects[] makes one per call for a snapshot (a JJ1 level made
		// ~19k a run, and that much logging could crash the logger's backend thread)
		jjOBJ::jjOBJ() : _refCount(1) {
		}
		jjOBJ::~jjOBJ() {
		}

		void jjOBJ::AddRef()
		{
			_refCount++;
		}

		void jjOBJ::Release()
		{
			if (--_refCount == 0) {
				this->~jjOBJ();
				asFreeMem(this);
			}
		}

		bool jjOBJ::get_isActive() const {
			// A script-controlled object is active while its hosting actor exists (a deleted one is gone at once)
			// Extended: and has a behavior: JJ2+ reports an object of BEHAVIOR::INACTIVE as not active, until it's given
			// one (st59)
			if (_wrapper != nullptr && behavior == 0u) {
				return false;
			}
			return (_wrapper != nullptr ? !_wrapper->GetState(Actors::ActorState::IsDestroyed) : _nativeActive);
		}

		jjOBJ* jjOBJ::objectHit(jjOBJ* target, std::uint32_t playerHandling) {
			if (target != nullptr) {
				ScriptLoader::FromActiveContext<LevelScriptLoader>()->ObjectHitByBullet(this, target, playerHandling);
			}
			return nullptr;
		}
		// Extended: the players near the object are thrown away from it (see LevelScriptLoader::BlastPlayers()). Hurting
		// players (a player's blast with PvP on) and blastObjects wait (not measured yet).
		void jjOBJ::blast(std::int32_t maxDistance, bool blastObjects) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			owner->BlastPlayers(xPos, yPos, (float)maxDistance, this);
			if (blastObjects) {
				owner->BlastObjects(this, maxDistance);
			}
		}

		void jjOBJ::behave1(std::uint32_t behavior, bool draw) {
			// A built-in behavior runs once and the object keeps its own (JJ2+ 6.6d); of them only the bullets are
			// emulated, the others do nothing
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->RunNativeBehavior(this, behavior);
		}
		void jjOBJ::behave2(jjBEHAVIOR behavior, bool draw) {
			asIScriptFunction* func = behavior;
			asIScriptObject* object = behavior;
			if (func == nullptr && object == nullptr) {
				behave1((std::uint32_t)behavior, draw);
				return;
			}
			this->behavior = behavior;
		}
		void jjOBJ::behave3(jjVOIDFUNCOBJ behavior, bool draw) {
			// The funcdef handle arrives as an AngelScript function pointer (see jjAddObjectEx)
			this->behavior = reinterpret_cast<asIScriptFunction*>(behavior);
		}

		std::int32_t jjOBJ::jjAddObject(std::uint8_t eventID, float xPixel, float yPixel, std::uint16_t creatorID, std::uint32_t creatorType, std::uint32_t behavior) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			// BEHAVIOR::DEFAULT takes the preset's behavior: JJ2 spawns a copy of jjObjectPresets[eventID], so a
			// script behavior given to the preset drives the new object (and runs right away)
			if (behavior == (std::uint32_t)-1) {
				std::int32_t id = owner->AddObjectFromPreset(eventID, xPixel, yPixel, creatorID, creatorType);
				if (id >= 0) {
					return id;
				}
				// Extended: a bullet is a script object flying by the emulated behavior, which runs right away (measured
				// in JJ2+ 6.6d, st45: a bouncer made at 300 is at 305 with xSpeed 5.25 when jjAddObject() returns)
				id = owner->AddBulletObject(eventID, xPixel, yPixel, creatorID, creatorType);
				if (id >= 0) {
					return id;
				}
			}
			// Otherwise the spawned actor runs its own native behavior; a custom `behavior` argument isn't applied
			std::int32_t id = owner->AddObjectFromEvent(eventID, xPixel, yPixel);
			if (jjOBJ* obj = owner->GetNativeObject(id)) {
				obj->_creatorID = creatorID;
				obj->_creatorType = creatorType;
			}
			if (id <= 0 && behavior != (std::uint32_t)-1) {
				// Extended: an event without an actor (bullets, ...) with a behavior of its own: JJ2+ makes the
				// preset's object with that behavior and runs it right away (st58: a BOUNCERBULLET made INACTIVE is
				// object 15 with eventID 2, where this returned 0)
				id = owner->AddScriptControlledObject(eventID, xPixel, yPixel, nullptr);
				if (auto* wrapper = runtime_cast<ScriptLegacyObject>(owner->GetScriptObject(id))) {
					jjOBJ* obj = wrapper->GetObject();
					obj->behavior = behavior;
					obj->_creatorID = creatorID;
					obj->_creatorType = creatorType;
					wrapper->RunBehavior(true);
				}
			}
			return id;
		}
		std::int32_t jjOBJ::jjAddObjectEx(std::uint8_t eventID, float xPixel, float yPixel, std::uint16_t creatorID, std::uint32_t creatorType, jjVOIDFUNCOBJ behavior) {
			// The funcdef handle is passed by AngelScript as an asIScriptFunction*; spawn a script-controlled object
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			std::int32_t id = owner->AddScriptControlledObject(eventID, xPixel, yPixel, reinterpret_cast<asIScriptFunction*>(behavior));
			// Record the creator on the persistent jjOBJ so scripts can read it back
			if (auto* wrapper = runtime_cast<ScriptLegacyObject>(owner->GetScriptObject(id))) {
				jjOBJ* obj = wrapper->GetObject();
				obj->_creatorID = creatorID;
				obj->_creatorType = creatorType;
				// JJ2 runs the behavior right away (the one of the JJ1 conversions doesn't know the object yet)
				asIScriptFunction* func = reinterpret_cast<asIScriptFunction*>(behavior);
				if (func != nullptr && StringView(func->GetName()) != "jj1Behavior"_s) {
					wrapper->RunBehavior(true);
				}
			}
			return id;
		}

		void jjOBJ::jjDeleteObject(std::int32_t objectID) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto* actor = owner->GetScriptObject(objectID);
			if (auto* wrapper = runtime_cast<ScriptLegacyObject>(actor)) {
				wrapper->Remove();		// silent removal
			} else if (actor != nullptr) {
				owner->RemoveNativeObject(actor);
			}
		}
		void jjOBJ::jjKillObject(std::int32_t objectID) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto* actor = owner->GetScriptObject(objectID);
			if (actor != nullptr) {
				actor->DecreaseHealth(INT32_MAX);	// kill (triggers perish)
			}
		}

		std::uint32_t jjOBJ::determineCurFrame(bool change) {
			auto& table = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable();
			std::uint32_t result = table.GetCurFrame((std::uint16_t)curAnim, (std::uint32_t)frameID);
			if (change) {
				curFrame = result;
			}
			return result;
		}

		std::uint16_t jjOBJ::get_creatorID() const {
			return _creatorID;
		}
		std::uint16_t jjOBJ::set_creatorID(std::uint16_t value) const {
			_creatorID = value;
			return _creatorID;
		}
		std::uint32_t jjOBJ::get_creatorType() const {
			return _creatorType;
		}
		std::uint32_t jjOBJ::set_creatorType(std::uint32_t value) const {
			_creatorType = value;
			return _creatorType;
		}

		int16_t jjOBJ::determineCurAnim(std::uint8_t setID, std::uint8_t animation, bool change) {
			auto& table = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable();
			std::int16_t result = (std::int16_t)(table.GetFirstAnim(setID) + animation);
			if (change) {
				curAnim = result;
			}
			return result;
		}

		std::uint32_t jjOBJ::get_bulletHandling() {
			return _bulletHandling;
		}
		std::uint32_t jjOBJ::set_bulletHandling(std::uint32_t value) {
			_bulletHandling = value;
			return _bulletHandling;
		}
		bool jjOBJ::get_ricochet() {
			return _ricochetProp;
		}
		bool jjOBJ::set_ricochet(bool value) {
			_ricochetProp = value;
			return _ricochetProp;
		}
		bool jjOBJ::get_freezable() {
			return _freezable;
		}
		bool jjOBJ::set_freezable(bool value) {
			_freezable = value;
			return _freezable;
		}
		bool jjOBJ::get_blastable() {
			return _blastable;
		}
		bool jjOBJ::set_blastable(bool value) {
			_blastable = value;
			return _blastable;
		}

		std::uint32_t jjOBJ::get_playerHandling() {
			return _playerHandling;
		}
		std::uint32_t jjOBJ::set_playerHandling(std::uint32_t value) {
			_playerHandling = value;
			return _playerHandling;
		}
		bool jjOBJ::get_isTarget() {
			return _isTarget;
		}
		bool jjOBJ::set_isTarget(bool value) {
			_isTarget = value;
			return _isTarget;
		}
		bool jjOBJ::get_triggersTNT() {
			return _triggersTNT;
		}
		bool jjOBJ::set_triggersTNT(bool value) {
			_triggersTNT = value;
			return _triggersTNT;
		}
		bool jjOBJ::get_deactivates() {
			return _deactivates;
		}
		bool jjOBJ::set_deactivates(bool value) {
			_deactivates = value;
			return _deactivates;
		}
		bool jjOBJ::get_scriptedCollisions() {
			return _scriptedCollisions;
		}
		bool jjOBJ::set_scriptedCollisions(bool value) {
			_scriptedCollisions = value;
			return _scriptedCollisions;
		}

		std::int32_t jjOBJ::get_var(std::uint8_t x) {
			return (x < MaxVars ? _vars[x] : 0);
		}
		std::int32_t jjOBJ::set_var(std::uint8_t x, std::int32_t value) {
			if (x < MaxVars) {
				_vars[x] = value;
			}
			return value;
		}

		std::int32_t jjOBJ::draw() {
			auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			const jjANIMFRAME* frame = _this->GetAnimTable().GetFrame(curFrame);
			if (frame != nullptr) {
				std::uint32_t mode = (freeze > 0 ? spriteType_FROZEN : (justHit > 0 ? spriteType_SINGLECOLOR : (frame->get_transparent() ? spriteType_TRANSLUCENT : spriteType_NORMAL)));
				_this->DrawWorldSprite(_this->GetAnimTable().GetGraphics(curFrame), xPos, yPos, direction, 1.0f, 1.0f, 4, mode, 15);
			}
			return 0;
		}
		std::int32_t jjOBJ::beSolid(bool shouldCheckForStompingLocalPlayers) {
			if (_wrapper != nullptr) {
				_wrapper->SetSolid(true);
			}
			return 0;
		}
		void jjOBJ::bePlatform(float xOld, float yOld, std::int32_t width, std::int32_t height) {
			if (_wrapper != nullptr) {
				_wrapper->BePlatform(xOld, yOld, width, height);
			}
		}
		void jjOBJ::clearPlatform() {
			if (_wrapper != nullptr) {
				_wrapper->ClearPlatform();
			}
		}
		void jjOBJ::putOnGround(bool precise) {
			// Snap the object down onto (or up out of) the nearest solid ground below its reference point.
			// `precise` scans pixel-by-pixel; the coarse mode steps in 4px increments (faster, tile-ish accuracy).
			// Masks live only on the sprite layer here, so this works regardless of the object's own layer.
			const float x = xPos;
			float y = yPos;
			const float step = precise ? 1.0f : 4.0f;
			const float maxSearch = 256.0f;	// guard against an off-map object scanning the whole level
			float searched = 0.0f;
			if (IsRegionMasked(AABBf(x, y, x + 1.0f, y + 1.0f))) {
				// Embedded in ground: rise until the reference pixel is clear
				while (searched < maxSearch && IsRegionMasked(AABBf(x, y, x + 1.0f, y + 1.0f))) {
					y -= step;
					searched += step;
				}
			} else {
				// Floating: descend until the pixel directly below becomes solid
				while (searched < maxSearch && !IsRegionMasked(AABBf(x, y + 1.0f, x + 1.0f, y + 2.0f))) {
					y += step;
					searched += step;
				}
			}
			yPos = y;
			ySpeed = 0.0f;
		}
		// Extended: as JJ2+ 6.6d (measured: once every 8 ticks; x speed, x acceleration and direction turn round, the
		// y speed is random, the bullet flies on); JJ2's own random numbers and its sparks aren't emulated
		bool jjOBJ::ricochet() {
			auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			std::int32_t now = _this->GetGameTicks();
			if (now - _lastRicochetTick < 8) {
				return false;
			}
			_lastRicochetTick = now;
			xSpeed = -xSpeed + 0.0f;
			xAcc = -xAcc + 0.0f;
			direction = (std::int8_t)-direction;
			ySpeed = Random().NextFloat(-5.0f, 5.0f);
			_this->PlaySample(Vector2f(xPos, yPos), sAMMO_BUL1 + (std::int32_t)Random().Next(0, 3), 63, 0, false, -1);
			return true;
		}
		std::int32_t jjOBJ::unfreeze(std::int32_t style) {
			// Thaw a frozen object; the shatter `style` effect isn't emulated for script-controlled objects
			std::int32_t wasFrozen = freeze;
			freeze = 0;
			return wasFrozen;
		}
		void jjOBJ::deleteObject() {
			if (_wrapper != nullptr) {
				_wrapper->Remove();
			} else if (_nativeActive) {
				if (auto* actor = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetScriptObject(objectID)) {
					LevelScriptLoader::RemoveNativeObject(actor);
				}
			}
		}
		void jjOBJ::deactivate() {
			// Script-controlled objects don't return to the event map, so deactivation despawns them
			if (_wrapper != nullptr) {
				_wrapper->Remove();
			} else if (_nativeActive) {
				if (auto* actor = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetScriptObject(objectID)) {
					LevelScriptLoader::RemoveNativeObject(actor);
				}
			}
		}
		void jjOBJ::pathMovement() {
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->PathMovement(this);
		}
		int32_t jjOBJ::fireBullet(std::uint8_t eventID) {
			return ScriptLoader::FromActiveContext<LevelScriptLoader>()->FireObjectBullet(this, eventID);
		}
		void jjOBJ::particlePixelExplosion(std::int32_t style) {
			jjAddParticlePixelExplosion(xPos, yPos, (int)curFrame, direction, style);
		}
		void jjOBJ::CopyPresetFrom(const jjOBJ* preset) {
			behavior = preset->behavior;
			energy = preset->energy;
			points = preset->points;
			killAnim = preset->killAnim;
			curAnim = preset->curAnim;
			curFrame = preset->curFrame;
			_bulletHandling = preset->_bulletHandling;
			_playerHandling = preset->_playerHandling;
			_isTarget = preset->_isTarget;
			_triggersTNT = preset->_triggersTNT;
			_deactivates = preset->_deactivates;
			_freezable = preset->_freezable;
			_blastable = preset->_blastable;
			_scriptedCollisions = preset->_scriptedCollisions;
			_ricochetProp = preset->_ricochetProp;
			direction = preset->direction;
			frameID = preset->frameID;
			lightType = preset->lightType;
			light = preset->light;
			special = preset->special;
			animSpeed = preset->animSpeed;
			counter = preset->counter;
			counterEnd = preset->counterEnd;
			xSpeed = preset->xSpeed;
			ySpeed = preset->ySpeed;
			xAcc = preset->xAcc;
			yAcc = preset->yAcc;
			objType = preset->objType;
			noHit = preset->noHit;
			state = preset->state;
			age = preset->age;
			for (std::int32_t i = 0; i < MaxVars; i++) {
				_vars[i] = preset->_vars[i];
			}
		}
		void jjOBJ::grantPickup(jjPLAYER* player, std::int32_t frequency) {
			if (player != nullptr) {
				ScriptLoader::FromActiveContext<LevelScriptLoader>()->GrantPickup(this, player->get_playerID(), frequency);
			}
		}

		std::int32_t jjOBJ::findNearestPlayerEx(std::int32_t maxDistance, std::int32_t& foundDistance) const {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto players = owner->GetPlayers();
			std::int32_t nearest = -1;
			float bestSq = (float)maxDistance * (float)maxDistance;
			for (std::int32_t i = 0; i < (std::int32_t)players.size(); i++) {
				Vector2f p = players[i]->GetPos();
				float dx = p.X - xPos;
				float dy = p.Y - yPos;
				float distSq = dx * dx + dy * dy;
				if (distSq <= bestSq) {
					bestSq = distSq;
					nearest = i;
				}
			}
			foundDistance = (nearest >= 0 ? (std::int32_t)std::sqrt(bestSq) : maxDistance);
			return nearest;
		}
		std::int32_t jjOBJ::findNearestPlayer(std::int32_t maxDistance) const {
			std::int32_t foundDistance;
			return findNearestPlayerEx(maxDistance, foundDistance);
		}

		bool jjOBJ::doesCollide(const jjOBJ* object, bool always) const {
			auto& table = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable();
			const jjANIMFRAME* frame = table.GetFrame(curFrame);
			return (object != nullptr && frame != nullptr && frame->doesCollide((std::int32_t)xPos, (std::int32_t)yPos, direction,
				table.GetFrame(object->curFrame), (std::int32_t)object->xPos, (std::int32_t)object->yPos, object->direction, always));
		}
		bool jjOBJ::doesCollidePlayer(const jjPLAYER* object, bool always) const {
			return (object != nullptr && object->doesCollide(this, always));
		}

		std::uint8_t jjPARTICLEPIXEL::get_color(std::int32_t i) const {
			return (i >= 0 && i < 8 ? _colors[i] : 0);
		}
		std::uint8_t jjPARTICLEPIXEL::set_color(std::int32_t i, std::uint8_t value) {
			return (i >= 0 && i < 8 ? (_colors[i] = value) : 0);
		}

		String jjPARTICLESTRING::get_text() const {
			std::size_t length = 0;
			while (length < 8 && _text[length] != '\0') {
				length++;
			}
			return String(_text, length);
		}
		void jjPARTICLESTRING::set_text(String text) {
			std::memset(_text, 0, sizeof(_text));
			std::memcpy(_text, text.data(), std::min(text.size(), (std::size_t)8));
		}

		std::uint16_t jjPARTICLETILE::get_tileID() const {
			return (std::uint16_t)(tile[0] | (tile[1] << 8));
		}
		std::uint16_t jjPARTICLETILE::set_tileID(std::uint16_t value) {
			tile[0] = (std::uint8_t)value;
			tile[1] = (std::uint8_t)(value >> 8);
			return value;
		}

		jjPLAYER::jjPLAYER(LevelScriptLoader* levelScripts, Actors::Player* player)
			: _levelScriptLoader(levelScripts), _player(player), _timerCallback(nullptr),
				_timerState(0), _timerLeft(0.0f), _timerPersists(false) {
			// Extended: the character the player started as (it was left 0)
			switch (player != nullptr ? player->_playerTypeOriginal : PlayerType::None) {
				case PlayerType::Jazz: charOrig = mJAZZ; break;
				case PlayerType::Spaz: charOrig = mSPAZ; break;
				case PlayerType::Lori: charOrig = mLORI; break;
				case PlayerType::Frog: charOrig = mFROG; break;
				default: break;
			}
		}
		jjPLAYER::~jjPLAYER() {
		}

		jjPLAYER& jjPLAYER::operator=(const jjPLAYER& o)
		{
			// Copy only the content, not the script proxy class
			//_value = o._value;
			return *this;
		}

		std::int32_t jjPLAYER::get_score() const {
			if (_player == nullptr) { return {}; }
			return _player->_score;
		}
		std::int32_t jjPLAYER::set_score(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_score = value;
			return _player->_score;
		}
		std::int32_t jjPLAYER::get_scoreDisplayed() const {
			if (_player == nullptr) { return {}; }
			return _player->_score;
		}
		std::int32_t jjPLAYER::set_scoreDisplayed(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_score = value;
			return _player->_score;
		}

		std::int32_t jjPLAYER::setScore(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_score = value;
			return _player->_score;
		}

		float jjPLAYER::get_xPos() const {
			if (_player == nullptr) { return {}; }
			return _player->_pos.X;
		}
		float jjPLAYER::set_xPos(float value) {
			if (_player == nullptr) { return {}; }
			// Extended: the hitbox goes along, as with MoveInstantly() (a platform tests it before the next update)
			_player->AABBInner = _player->AABBInner + Vector2f(value - _player->_pos.X, 0.0f);
			_player->_pos.X = value;
			// A scripted move is a teleport, not a path the player walked, so nothing between the two positions
			// may be collided with or triggered (see Actors::ActorBase::ResetPathTracking())
			_player->ResetPathTracking();
			return _player->_pos.X;
		}
		float jjPLAYER::get_yPos() const {
			if (_player == nullptr) { return {}; }
			return _player->_pos.Y;
		}
		float jjPLAYER::set_yPos(float value) {
			if (_player == nullptr) { return {}; }
			_player->AABBInner = _player->AABBInner + Vector2f(0.0f, value - _player->_pos.Y);
			_player->_pos.Y = value;
			_player->ResetPathTracking();
			return _player->_pos.Y;
		}
		float jjPLAYER::get_xAcc() const {
			if (_player == nullptr) { return {}; }
			return _player->_externalForce.X;
		}
		float jjPLAYER::set_xAcc(float value) {
			if (_player == nullptr) { return {}; }
			_player->_externalForce.X = value;
			return _player->_externalForce.X;
		}
		float jjPLAYER::get_yAcc() const {
			if (_player == nullptr) { return {}; }
			return _player->_externalForce.Y;
		}
		float jjPLAYER::set_yAcc(float value) {
			if (_player == nullptr) { return {}; }
			_player->_externalForce.Y = value;
			return _player->_externalForce.Y;
		}
		float jjPLAYER::get_xOrg() const {
			if (_player == nullptr) { return {}; }
			// The "origin" is the position the player respawns at, i.e. the last checkpoint
			return _player->_checkpointPos.X;
		}
		float jjPLAYER::set_xOrg(float value) {
			if (_player == nullptr) { return {}; }
			_player->_checkpointPos.X = value;
			return _player->_checkpointPos.X;
		}
		float jjPLAYER::get_yOrg() const {
			if (_player == nullptr) { return {}; }
			return _player->_checkpointPos.Y;
		}
		float jjPLAYER::set_yOrg(float value) {
			if (_player == nullptr) { return {}; }
			_player->_checkpointPos.Y = value;
			return _player->_checkpointPos.Y;
		}
		float jjPLAYER::get_jumpStrength() const {
			if (_player == nullptr) { return -10.0f; }
			return _player->_jumpStrength;
		}
		float jjPLAYER::set_jumpStrength(float value) {
			if (_player == nullptr) { return value; }
			_player->_jumpStrength = value;
			return value;
		}
		float jjPLAYER::get_xSpeed() {
			if (_player == nullptr) { return {}; }
			return _player->_speed.X;
		}
		float jjPLAYER::set_xSpeed(float value) {
			if (_player == nullptr) { return {}; }
			_player->_speed.X = value;
			return value;
		}
		float jjPLAYER::get_ySpeed() {
			if (_player == nullptr) { return {}; }
			return _player->_speed.Y;
		}
		float jjPLAYER::set_ySpeed(float value) {
			if (_player == nullptr) { return {}; }
			_player->_speed.Y = value;
			return value;
		}

		void jjPLAYER::freeze(bool frozen) {
			if (_player == nullptr) { return; }
			if (frozen) {
				_player->_frozenTimeLeft = 180.0f;
				_player->_renderer.AnimPaused = true;
			} else if (_player->_frozenTimeLeft > 0.01f) {
				_player->_frozenTimeLeft = 0.01f;
			}
		}
		std::int32_t jjPLAYER::get_currTile() {
			if (_player == nullptr) { return {}; }
			auto pos = _player->_pos;
			return ((std::int32_t)pos.X / 32) + ((std::int32_t)pos.Y / 32 * 65536);
		}
		bool jjPLAYER::startSugarRush(std::int32_t time) {
			if (_player == nullptr) { return {}; }
			// not while the player's bossActivated is set
			if (bossActive) {
				return false;
			}
			_player->ActivateSugarRush((float)time * 60.0f / 70.0f);
			return true;
		}
		std::int8_t jjPLAYER::get_health() const {
			if (_player == nullptr) { return {}; }
			return (std::int8_t)_player->_health;
		}
		std::int8_t jjPLAYER::set_health(std::int8_t value) {
			if (_player == nullptr) { return {}; }
			_player->SetHealth(value);
			return value;
		}

		std::int32_t jjPLAYER::get_fastfire() const {
			if (_player == nullptr) { return {}; }
			return (_player->_inventory.WeaponUpgrades[(std::int32_t)WeaponType::Blaster] >> 1);
		}
		std::int32_t jjPLAYER::set_fastfire(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_inventory.WeaponUpgrades[(std::int32_t)WeaponType::Blaster] = (std::uint8_t)((_player->_inventory.WeaponUpgrades[(std::int32_t)WeaponType::Blaster] & 0x1) | (value << 1));
			return value;
		}

		// Extended: JJ2 numbers the weapons from 1 (WEAPON::BLASTER), 0 (WEAPON::CURRENT) is the current one
		static std::int32_t WeaponIndex(std::uint8_t index, WeaponType current) {
			return (index >= 1 && index <= 9 ? index - 1 : (std::int32_t)current);
		}

		std::int8_t jjPLAYER::get_currWeapon() const {
			if (_player == nullptr) { return 1; }
			return (std::int8_t)((std::int32_t)_player->_currentWeapon + 1);
		}
		std::int8_t jjPLAYER::set_currWeapon(std::int8_t value) {
			if (_player == nullptr) { return {}; }
			if (value < 1 || value > 9) {
				return get_currWeapon();
			}
			_player->_currentWeapon = (WeaponType)(value - 1);
			return value;
		}

		/*std::int32_t jjPLAYER::get_lives() const {
			if (_player == nullptr) { return {}; }
			return _player->_lives;
		}
		std::int32_t jjPLAYER::set_lives(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_lives = value;
			return _player->_lives;
		}*/

		// As JJ2+ 6.6d (st187): invincibility is negative while blinking (spawn, hurt) and counts up to 0, positive
		// with the shield/sparkles and counts down; a script writing it chooses which (and clears the blink counter)
		std::int32_t jjPLAYER::get_invincibility() const {
			if (_player == nullptr) { return {}; }
			std::int32_t ticks = (std::int32_t)(_player->_invulnerableTime * 70.0f / FrameTimer::FramesPerSecond);
			return (_player->GetInvulnerableType() == Actors::Player::InvulnerableType::Blinking ? -ticks : ticks);
		}
		std::int32_t jjPLAYER::set_invincibility(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->SetInvulnerability(std::abs(value) * FrameTimer::FramesPerSecond / 70.0f,
				value < 0 ? Actors::Player::InvulnerableType::Blinking : Actors::Player::InvulnerableType::Shielded);
			_player->_scriptBlink = 0.0f;
			return value;
		}

		// As JJ2+ 6.6d (st187): its own counter, set with invincibility by spawn/hurt blinking, towards 0 either way
		std::int32_t jjPLAYER::get_blink() const {
			if (_player == nullptr) { return {}; }
			return (std::int32_t)(_player->_scriptBlink * 70.0f / FrameTimer::FramesPerSecond);
		}
		std::int32_t jjPLAYER::set_blink(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_scriptBlink = value * FrameTimer::FramesPerSecond / 70.0f;
			return value;
		}

		std::int32_t jjPLAYER::extendInvincibility(std::int32_t duration) {
			if (_player == nullptr) { return {}; }
			// As JJ2+ 6.6d (st187): from what is left (a blinking one counted as positive), and positive after it
			// (-50 extended by 30 is 80); never below zero
			float left = std::max(_player->_invulnerableTime + duration * FrameTimer::FramesPerSecond / 70.0f, 0.0f);
			_player->SetInvulnerability(left, Actors::Player::InvulnerableType::Shielded);
			return (std::int32_t)(left * 70.0f / FrameTimer::FramesPerSecond);
		}

		std::int32_t jjPLAYER::get_food() const {
			if (_player == nullptr) { return {}; }
			return _player->_inventory.FoodEaten;
		}
		std::int32_t jjPLAYER::set_food(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_inventory.FoodEaten = value;
			return _player->_inventory.FoodEaten;
		}
		std::int32_t jjPLAYER::get_coins() const {
			if (_player == nullptr) { return {}; }
			return _player->_inventory.Coins;
		}
		std::int32_t jjPLAYER::set_coins(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_inventory.Coins = value;
			return _player->_inventory.Coins;
		}

		bool jjPLAYER::testForCoins(std::int32_t numberOfCoins) {
			if (_player == nullptr) { return {}; }
			if (numberOfCoins > _player->_inventory.Coins) {
				return false;
			}
			_player->AddCoins(-numberOfCoins);
			return true;
		}
		std::int32_t jjPLAYER::get_gems(std::uint32_t type) const {
			if (_player == nullptr) { return {}; }
			return (type < arraySize(_player->_inventory.Gems) ? _player->_inventory.Gems[type] : 0);
		}
		std::int32_t jjPLAYER::set_gems(std::uint32_t type, std::int32_t value) {
			if (_player == nullptr) { return {}; }
			if (type < arraySize(_player->_inventory.Gems)) {
				_player->_inventory.Gems[type] = value;
			}
			return (type < arraySize(_player->_inventory.Gems) ? _player->_inventory.Gems[type] : 0);
		}
		bool jjPLAYER::testForGems(std::int32_t numberOfGems, std::uint32_t type) {
			if (_player == nullptr) { return {}; }
			std::uint8_t currentCount = (type < arraySize(_player->_inventory.Gems) ? _player->_inventory.Gems[type] : 0);
			if (numberOfGems <= currentCount) {
				if (numberOfGems > 0) {
					_player->_inventory.Gems[type] -= numberOfGems;
				}
				return true;
			}
			// TODO: Show warning message
			return false;
		}

		std::int32_t jjPLAYER::get_shieldType() const {
			if (_player == nullptr) { return {}; }
			return (std::int32_t)_player->_activeShield;
		}
		std::int32_t jjPLAYER::set_shieldType(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			if (value >= 0 && value < (std::int32_t)ShieldType::Count) {
				_player->_activeShield = (ShieldType)value;
			}
			return value;
		}
		std::int32_t jjPLAYER::get_shieldTime() const {
			if (_player == nullptr) { return {}; }
			return (std::int32_t)(_player->_activeShieldTime * 70.0f / FrameTimer::FramesPerSecond);
		}
		std::int32_t jjPLAYER::set_shieldTime(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_activeShieldTime = value * FrameTimer::FramesPerSecond / 70.0f;
			return value;
		}

		std::int32_t jjPLAYER::get_rolling() const {
			if (_player == nullptr) { return {}; }
			return (std::int32_t)(_player->_inTubeTime * 70.0f / FrameTimer::FramesPerSecond);
		}
		std::int32_t jjPLAYER::set_rolling(std::int32_t value) {
			if (_player == nullptr) { return {}; }
		
			if (value > 0) {
				if (_player->_inTubeTime <= 0) {
					_player->EndDamagingMove();
					_player->SetAnimation(AnimState::Dash | AnimState::Jump);
					_player->_controllable = false;
					_player->SetState(Actors::ActorState::CanJump | Actors::ActorState::ApplyGravitation, false);
				}
				_player->_inTubeTime = value * FrameTimer::FramesPerSecond / 70.0f;
			} else {
				if (_player->_inTubeTime > 0) {
					_player->_controllable = true;
					_player->SetState(Actors::ActorState::ApplyGravitation | Actors::ActorState::CollideWithTileset, true);
					_player->_inTubeTime = 0.0f;
				}
			}
		
			return value;
		}

		std::int8_t jjPLAYER::get_playerID() const {
			if (_player == nullptr) { return (std::int8_t)_slot; }
			return (std::int8_t)_player->_playerIndex;
		}
		std::int32_t jjPLAYER::get_localPlayerID() const {
			if (_player == nullptr) { return {}; }
			return _player->_playerIndex;
		}

		bool jjPLAYER::get_running() const {
			if (_player == nullptr) { return {}; }
			return _player->_isRunPressed;
		}
		bool jjPLAYER::set_running(bool value) {
			if (_player == nullptr) { return {}; }
			_player->_isRunPressed = value;
			return _player->_isRunPressed;
		}

		std::int32_t jjPLAYER::get_stoned() {
			if (_player == nullptr) { return {}; }
			return (std::int32_t)(_player->_dizzyTime * 70.0f / FrameTimer::FramesPerSecond);
		}
		std::int32_t jjPLAYER::set_stoned(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			_player->SetDizzy(value * FrameTimer::FramesPerSecond / 70.0f);
			return value;
		}

		// Extended: as the event with these parameters (noclip is "Become No-clip"); trigSample isn't done, nor by the event
		void jjPLAYER::suckerTube(std::int32_t xSpeed, std::int32_t ySpeed, bool center, bool noclip, bool trigSample) {
			if (_player == nullptr) { return; }
			_player->EnterTube(_player->_pos, (float)(std::int8_t)xSpeed, (float)(std::int8_t)ySpeed, noclip, center, center);
		}
		void jjPLAYER::poleSpin(float xSpeed, float ySpeed, std::uint32_t delay) {
			if (_player == nullptr) { return; }
			// Extended: the speeds are JJ2's units, as a spring's
			_player->ScriptPoleSpin(Vector2f(xSpeed, ySpeed) * Actors::Player::LegacyFrameRateScale, (std::int32_t)std::min(delay, 0x7FFFFFFFu));
		}
		// Extended: as a spring of these speeds (JJ2's units; the converted springs carry them the same way). Each
		// axis is a spring of its own, the other axis kept; one left at 0 is stopped unless keepZeroSpeeds.
		void jjPLAYER::spring(float xSpeed, float ySpeed, bool keepZeroSpeeds, bool sample) {
			if (_player == nullptr) { return; }
			auto* p = _player;
			Vector2f force(xSpeed * Actors::Player::LegacyFrameRateScale, ySpeed * Actors::Player::LegacyFrameRateScale);
			if (_levelScriptLoader->_levelHandler->IsReforged()) {
				// Reforged springs have strengths of their own (see Spring::OnActivatedAsync()): sideways 9.5 for every
				// colour, upwards 1.25, 1.50 and 1.68 for JJ2's 16, 24 and 32 (in between and beyond, along those lines)
				float ax = std::abs(xSpeed), ay = std::abs(ySpeed);
				float h = 9.5f * std::min(ax / 16.0f, 1.0f);
				float v = (ay <= 16.0f ? 1.25f * ay / 16.0f : (ay <= 24.0f ? 1.25f + (ay - 16.0f) * (0.25f / 8.0f) : 1.50f + (ay - 24.0f) * (0.18f / 8.0f)));
				force = Vector2f(xSpeed < 0.0f ? -h : h, ySpeed < 0.0f ? -v : v);
			}
			bool removeSpecialMove = false;
			if (force.X != 0.0f) {
				p->OnHitSpring(p->_pos, Vector2f(force.X, 0.0f), keepZeroSpeeds, keepZeroSpeeds || force.Y != 0.0f, removeSpecialMove);
			}
			if (force.Y != 0.0f) {
				p->OnHitSpring(p->_pos, Vector2f(0.0f, force.Y), keepZeroSpeeds || force.X != 0.0f, keepZeroSpeeds, removeSpecialMove);
			}
			if (force.X == 0.0f && force.Y == 0.0f && !keepZeroSpeeds) {
				p->_speed = Vector2f::Zero;
				p->_externalForce = Vector2f::Zero;
			}
			if (removeSpecialMove) {
				p->_controllable = true;
				p->EndDamagingMove();
			}
			if (sample && (xSpeed != 0.0f || ySpeed != 0.0f)) {
				// SOUND::SPRING_SPRING1 sideways, COMMON_SPRING1 up, SPRING_BOING_DOWN down
				std::int32_t id = (xSpeed != 0.0f ? 444 : (ySpeed < 0.0f ? 163 : 443));
				_levelScriptLoader->PlaySample(p->_pos, id, 63, 0, false, -1);
			}
		}

		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		bool jjPLAYER::get_isConnecting() const {
			noop();
			// TODO Whether the player is a client who has not finished joining the current online server yet.
			return false;
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		bool jjPLAYER::get_isIdle() const {
			noop();
			// TODO: Whether the player is idle and does not appear in the level or player list. Currently this can only ever be true of the server.
			return false;
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		bool jjPLAYER::get_isOut() const {
			noop();
			// TODO: Equals true if the player has lost all their lives (or joined too late) in an LRS-based gamemode.
			return false;
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		bool jjPLAYER::get_isSpectating() const {
			noop();
			// TODO: Equals true if the player is spectating normally, i.e. not forced into spectating by being out or an idle server.
			return false;
		}
		bool jjPLAYER::get_isInGame() const {
			if (_player == nullptr) { return false; }
			// isActive and not isConnecting, isIdle, isOut or isSpectating: offline a player is always all of that
			return true;
		}

		String jjPLAYER::get_name() const {
			if (_player == nullptr) { return {}; }
			return (_name.empty() ? String("Player"_s + (char)('0' + _player->_playerIndex)) : _name);
		}
		String jjPLAYER::get_nameUnformatted() const {
			return get_name();
		}
		bool jjPLAYER::setName(const String& name) {
			_name = name;
			return true;
		}
		std::int8_t jjPLAYER::get_light() const {
			if (_player == nullptr) { return {}; }
			return _player->_scriptLight;
		}
		std::int8_t jjPLAYER::set_light(std::int8_t value) {
			if (_player == nullptr) { return {}; }
			return (_player->_scriptLight = value);
		}
		std::uint32_t jjPLAYER::get_lightType() const {
			if (_player == nullptr) { return {}; }
			return _player->_scriptLightType;
		}
		std::uint32_t jjPLAYER::set_lightType(std::uint32_t value) {
			if (_player == nullptr) { return {}; }
			return (_player->_scriptLightType = (std::uint8_t)value);
		}
		std::uint32_t jjPLAYER::get_fur() const {
			if (_player == nullptr) { return {}; }
			// The engine packs one fur-section start index per byte, matching the JJ2+ 4-byte fur model
			return _player->_furColor;
		}
		std::uint32_t jjPLAYER::set_fur(std::uint32_t value) {
			if (_player == nullptr) { return {}; }
			_player->_furColor = value;
			_player->RefreshColorPalette();
			return value;
		}
		void jjPLAYER::getFur(std::uint8_t& a, std::uint8_t& b, std::uint8_t& c, std::uint8_t& d) const {
			if (_player == nullptr) { return; }
			std::uint32_t fur = _player->_furColor;
			a = (std::uint8_t)(fur & 0xFF);
			b = (std::uint8_t)((fur >> 8) & 0xFF);
			c = (std::uint8_t)((fur >> 16) & 0xFF);
			d = (std::uint8_t)((fur >> 24) & 0xFF);
		}
		void jjPLAYER::setFur(std::uint8_t a, std::uint8_t b, std::uint8_t c, std::uint8_t d) {
			if (_player == nullptr) { return; }
			_player->_furColor = (std::uint32_t)a | ((std::uint32_t)b << 8) | ((std::uint32_t)c << 16) | ((std::uint32_t)d << 24);
			_player->RefreshColorPalette();
		}

		bool jjPLAYER::get_noFire() const {
			if (_player == nullptr) { return {}; }
			return !_player->_weaponAllowed;
		}
		bool jjPLAYER::set_noFire(bool value) {
			if (_player == nullptr) { return {}; }
			_player->_weaponAllowed = !value;
			return value;
		}
		bool jjPLAYER::get_antiGrav() const {
			// what the script set (an airboard or copter turns the player's gravity off too, which JJ2+ doesn't count)
			if (_player == nullptr) { return {}; }
			return _antiGrav;
		}
		bool jjPLAYER::set_antiGrav(bool value) {
			if (_player == nullptr) { return {}; }
			_antiGrav = value;
			_player->SetState(Actors::ActorState::ApplyGravitation, !value);
			return value;
		}
		// Extended: not drawn (JJ2+: "Invisible players don't have their sprites or names drawn")
		bool jjPLAYER::get_invisibility() const {
			if (_player == nullptr) { return {}; }
			return _player->_scriptInvisible;
		}
		bool jjPLAYER::set_invisibility(bool value) {
			if (_player == nullptr) { return {}; }
			_player->_scriptInvisible = value;
			return value;
		}
		bool jjPLAYER::get_noclipMode() const {
			if (_player == nullptr) { return {}; }
			return !_player->GetState(Actors::ActorState::CollideWithTileset);
		}
		bool jjPLAYER::set_noclipMode(bool value) {
			if (_player == nullptr) { return {}; }
			// Toggles tileset collision so the player can pass through level geometry
			_player->SetState(Actors::ActorState::CollideWithTileset, !value);
			return value;
		}
		std::uint8_t jjPLAYER::get_lighting() const {
			if (_player == nullptr) { return {}; }
			// (the player's own view's light)
			return (std::uint8_t)(_levelScriptLoader->_levelHandler->GetAmbientLight(_player) * 100.0f + 0.5f);
		}
		std::uint8_t jjPLAYER::set_lighting(std::uint8_t value) {
			if (_player == nullptr) { return {}; }
			_levelScriptLoader->_levelHandler->SetAmbientLight(_player, value / 100.0f);	// Extended: 100 is full
			return value;
		}
		std::uint8_t jjPLAYER::resetLight() {
			std::uint8_t value = (std::uint8_t)(_levelScriptLoader->_levelHandler->GetDefaultAmbientLight() * 100.0f + 0.5f);
			return set_lighting(value);
		}

		bool jjPLAYER::get_playerKeyLeftPressed() {
			if (_player == nullptr) { return {}; }
			return _player->_levelHandler->PlayerActionPressed(_player, PlayerAction::Left);
		}
		bool jjPLAYER::get_playerKeyRightPressed() {
			if (_player == nullptr) { return {}; }
			return _player->_levelHandler->PlayerActionPressed(_player, PlayerAction::Right);
		}
		bool jjPLAYER::get_playerKeyUpPressed() {
			if (_player == nullptr) { return {}; }
			return _player->_levelHandler->PlayerActionPressed(_player, PlayerAction::Up);
		}
		bool jjPLAYER::get_playerKeyDownPressed() {
			if (_player == nullptr) { return {}; }
			return _player->_levelHandler->PlayerActionPressed(_player, PlayerAction::Down);
		}
		bool jjPLAYER::get_playerKeyFirePressed() {
			if (_player == nullptr) { return {}; }
			return _player->_levelHandler->PlayerActionPressed(_player, PlayerAction::Fire);
		}
		bool jjPLAYER::get_playerKeySelectPressed() {
			if (_player == nullptr) { return {}; }
			return _player->_levelHandler->PlayerActionPressed(_player, PlayerAction::ChangeWeapon);
		}
		bool jjPLAYER::get_playerKeyJumpPressed() {
			if (_player == nullptr) { return {}; }
			return _player->_levelHandler->PlayerActionPressed(_player, PlayerAction::Jump);
		}
		bool jjPLAYER::get_playerKeyRunPressed() {
			if (_player == nullptr) { return {}; }
			return _player->_levelHandler->PlayerActionPressed(_player, PlayerAction::Run);
		}
		bool jjPLAYER::set_playerKeyLeftPressed(bool value) {
			if (_player == nullptr) { return {}; }
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->OverridePlayerInput(_player, PlayerAction::Left, value);
			return value;
		}
		bool jjPLAYER::set_playerKeyRightPressed(bool value) {
			if (_player == nullptr) { return {}; }
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->OverridePlayerInput(_player, PlayerAction::Right, value);
			return value;
		}
		bool jjPLAYER::set_playerKeyUpPressed(bool value) {
			if (_player == nullptr) { return {}; }
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->OverridePlayerInput(_player, PlayerAction::Up, value);
			return value;
		}
		bool jjPLAYER::set_playerKeyDownPressed(bool value) {
			if (_player == nullptr) { return {}; }
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->OverridePlayerInput(_player, PlayerAction::Down, value);
			return value;
		}
		bool jjPLAYER::set_playerKeyFirePressed(bool value) {
			if (_player == nullptr) { return {}; }
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->OverridePlayerInput(_player, PlayerAction::Fire, value);
			return value;
		}
		bool jjPLAYER::set_playerKeySelectPressed(bool value) {
			if (_player == nullptr) { return {}; }
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->OverridePlayerInput(_player, PlayerAction::ChangeWeapon, value);
			return value;
		}
		bool jjPLAYER::set_playerKeyJumpPressed(bool value) {
			if (_player == nullptr) { return {}; }
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->OverridePlayerInput(_player, PlayerAction::Jump, value);
			return value;
		}
		bool jjPLAYER::set_playerKeyRunPressed(bool value) {
			if (_player == nullptr) { return {}; }
			ScriptLoader::FromActiveContext<LevelScriptLoader>()->OverridePlayerInput(_player, PlayerAction::Run, value);
			return value;
		}

		bool jjPLAYER::get_powerup(std::uint8_t index) {
			if (_player == nullptr) { return {}; }
			return (_player->_inventory.WeaponUpgrades[WeaponIndex(index, _player->_currentWeapon)] & 0x01) == 0x01;
		}
		bool jjPLAYER::set_powerup(std::uint8_t index, bool value) {
			if (_player == nullptr) { return {}; }
			// The bits above the powerup are the fast fire
			auto& upgrades = _player->_inventory.WeaponUpgrades[WeaponIndex(index, _player->_currentWeapon)];
			upgrades = (std::uint8_t)((upgrades & ~0x01) | (value ? 0x01 : 0x00));
			return value;
		}
		std::int32_t jjPLAYER::get_ammo(std::uint8_t index) const {
			if (_player == nullptr) { return {}; }
			// Extended: whole shots (the engine counts 256 to one; the blaster has no end)
			std::uint32_t ammo = _player->_inventory.WeaponAmmo[WeaponIndex(index, _player->_currentWeapon)];
			return (ammo == Actors::Player::AmmoUnlimited ? 99 : (std::int32_t)(ammo / 256));
		}
		std::int32_t jjPLAYER::set_ammo(std::uint8_t index, std::int32_t value) {
			if (_player == nullptr) { return {}; }
			auto& ammo = _player->_inventory.WeaponAmmo[WeaponIndex(index, _player->_currentWeapon)];
			if (ammo != Actors::Player::AmmoUnlimited) {
				// Extended: never raised past the ammo limit; a count already above it is kept, lowering always works
				std::int32_t old = (std::int32_t)(ammo / 256), limit = _player->GetAmmoLimit();
				std::int32_t v = std::clamp(value, 0, 9999);
				if (v > limit && v > old) {
					v = std::max(old, limit);
				}
				ammo = (std::uint32_t)(v * 256);
			}
			return value;
		}
		std::int32_t jjPLAYER::get_max_ammunition(std::uint8_t index) const {
			if (_player == nullptr) { return {}; }
			return _player->GetAmmoLimit();
		}

		bool jjPLAYER::offsetPosition(std::int32_t xPixels, std::int32_t yPixels) {
			if (_player == nullptr) { return {}; }

			Vector2f pos = _player->GetPos();
			_player->WarpToPosition(Vector2f(pos.X + xPixels, pos.Y + yPixels), WarpFlags::Fast);
			return true;
		}
		bool jjPLAYER::warpToTile(std::int32_t xTile, std::int32_t yTile, bool fast) {
			if (_player == nullptr) { return {}; }

			_player->WarpToPosition(Vector2f(xTile * TileSet::DefaultTileSize + Tiles::TileSet::DefaultTileSize / 2,
				yTile * TileSet::DefaultTileSize + Tiles::TileSet::DefaultTileSize / 2),
				fast ? WarpFlags::Fast : WarpFlags::Default);
			return true;
		}
		bool jjPLAYER::warpToID(std::uint8_t warpID, bool fast) {
			if (_player == nullptr) { return {}; }

			auto events = _levelScriptLoader->_levelHandler->EventMap();
			Vector2f c = events->GetWarpTarget(warpID);
			if (c.X >= 0.0f && c.Y >= 0.0f) {
				_player->WarpToPosition(c, fast ? WarpFlags::Fast : WarpFlags::Default);
				return true;
			}
			return false;
		}

		// Extended: the next character (measured in JJ2+ 6.6d, st32): JAZZ, SPAZ, LORI, BIRD, FROG, BIRD2 and round again,
		// or JAZZ, SPAZ, LORI among the rabbits. The birds cannot be played here, so they are passed over.
		std::uint32_t jjPLAYER::morph(bool rabbitsOnly, bool morphEffect) {
			static constexpr std::uint32_t All[] = { mJAZZ, mSPAZ, mLORI, mFROG };
			std::int32_t count = (rabbitsOnly ? 3 : 4);
			std::uint32_t now = get_charCurr();
			std::uint32_t next = All[0];
			for (std::int32_t i = 0; i < count; i++) {
				if (All[i] == now) {
					next = All[(i + 1) % count];
					break;
				}
			}
			return morphTo(next, morphEffect);
		}
		// Extended: CHAR::Char are the numbers of the characters' animation sets
		static PlayerType CharToPlayerType(std::uint32_t value) {
			switch (value) {
				case mJAZZ: return PlayerType::Jazz;
				case mSPAZ: return PlayerType::Spaz;
				case mLORI: return PlayerType::Lori;
				case mFROG: return PlayerType::Frog;
				default: return PlayerType::None;
			}
		}
		std::uint32_t jjPLAYER::morphTo(std::uint32_t charNew, bool morphEffect) {
			if (_player == nullptr) { return {}; }
			std::uint32_t before = get_charCurr();
			// (birds cannot be played here)
			PlayerType type = CharToPlayerType(charNew);
			if (type != PlayerType::None) {
				_player->MorphTo(type);
			}
			MorphEffect(before, morphEffect);
			return get_charCurr();
		}
		std::uint32_t jjPLAYER::revertMorph(bool morphEffect) {
			if (_player == nullptr) { return {}; }
			std::uint32_t before = get_charCurr();
			_player->MorphRevert();
			MorphEffect(before, morphEffect);
			return get_charCurr();
		}
		void jjPLAYER::MorphEffect(std::uint32_t before, bool morphEffect) {
			// Extended: a morph with the effect into anything but the frog (which has its own transformation) gives 36
			// ticks of morphing explosions (JJ2+ 6.6d, st172/st173)
			std::uint32_t now = get_charCurr();
			if (morphEffect && now != before && now != mFROG) {
				MorphLeft = 36;
			}
		}
		std::uint32_t jjPLAYER::get_charCurr() const {
			if (_player == nullptr) { return {}; }
			switch (_player->_playerType) {
				case PlayerType::Jazz: return mJAZZ;
				case PlayerType::Spaz: return mSPAZ;
				case PlayerType::Lori: return mLORI;
				case PlayerType::Frog: return mFROG;
				default: return 0;
			}
		}

		void jjPLAYER::kill() {
			if (_player == nullptr) { return; }
			_player->DecreaseHealth(INT32_MAX);
		}
		bool jjPLAYER::hurt(std::int8_t damage, bool forceHurt, jjPLAYER* attacker) {
			if (_player == nullptr) { return {}; }
			// forceHurt gets past the invulnerability (the blinking after a hit included); whether it hurt is returned.
			// The attacker only matters online (who gets the roast), which is not here yet
			return _player->TakeDamage(damage, 0.0f, forceHurt);
		}

		std::uint32_t jjPLAYER::get_timerState() const {
			return _timerState;
		}
		bool jjPLAYER::get_timerPersists() const {
			return _timerPersists;
		}
		bool jjPLAYER::set_timerPersists(bool value) {
			_timerPersists = value;
			return value;
		}
		std::uint32_t jjPLAYER::timerStart(std::int32_t ticks, bool startPaused) {
			_timerLeft = (float)ticks * FrameTimer::FramesPerSecond / 70;
			_timerState = (startPaused ? 2 : 1);
			return _timerState;
		}
		std::uint32_t jjPLAYER::timerPause() {
			_timerState = 2; // PAUSED
			return _timerState;
		}
		std::uint32_t jjPLAYER::timerResume() {
			_timerState = 1; // STARTED
			return _timerState;
		}
		std::uint32_t jjPLAYER::timerStop() {
			_timerLeft = 0.0f;
			_timerState = 0; // STOPPED
			return _timerState;
		}
		std::int32_t jjPLAYER::get_timerTime() const {
			std::int32_t jjTicksLeft = (std::int32_t)(_timerLeft * 70 / FrameTimer::FramesPerSecond);
			return jjTicksLeft;
		}
		std::int32_t jjPLAYER::set_timerTime(std::int32_t value) {
			_timerLeft = (float)value * FrameTimer::FramesPerSecond / 70;
			return value;
		}
		void jjPLAYER::timerFunction(const String& functionName) {
			asIScriptFunction* func = _levelScriptLoader->GetMainModule()->GetFunctionByName(String::nullTerminatedView(functionName).data());
			SetTimerCallback(func);
		}
		void jjPLAYER::timerFunctionPtr(void* function) {
			SetTimerCallback(static_cast<asIScriptFunction*>(function));
		}
		void jjPLAYER::timerFunctionFuncPtr(void* function) {
			SetTimerCallback(static_cast<asIScriptFunction*>(function));
		}
		void jjPLAYER::SetTimerCallback(asIScriptFunction* func) {
			// Extended: the callback (a delegate may have no other owner) is kept with a reference of its own
			if (func != nullptr) {
				func->AddRef();
			}
			if (_timerCallback != nullptr) {
				static_cast<asIScriptFunction*>(_timerCallback)->Release();
			}
			_timerCallback = func;
		}

		bool jjPLAYER::activateBoss(bool activate) {
			if (_player == nullptr) { return {}; }
			// false ends the boss fight (the boss bar goes)
			if (!activate) {
				_levelScriptLoader->_levelHandler->SetActiveBoss(nullptr);
				return true;
			}
			// Extended: a script object named by jjP.boss is the boss (its energy shows in the boss bar)
			if (bossNumber > 0) {
				if (auto* wrapper = runtime_cast<ScriptLegacyObject>(_levelScriptLoader->GetScriptObject(bossNumber))) {
					bossActive = wrapper->ActivateAsBoss();
					return bossActive;
				}
			}
			_levelScriptLoader->_levelHandler->BroadcastTriggeredEvent(_player, EventType::AreaActivateBoss, nullptr);
			return true;
		}
		bool jjPLAYER::limitXScroll(std::uint16_t left, std::uint16_t width) {
			if (_player == nullptr) { return {}; }

			_levelScriptLoader->_levelHandler->LimitCameraView(_player, _player->_pos, left * Tiles::TileSet::DefaultTileSize, width * Tiles::TileSet::DefaultTileSize);
			return true;
		}
		// Extended: JJ2+'s rules: a bool axis is freed (true) or left as it is (false); not instant takes about half a second
		void jjPLAYER::cameraFreezeFF(float xPixel, float yPixel, bool centered, bool instant) {
			if (_player == nullptr) { return; }
			_levelScriptLoader->_levelHandler->OverrideCameraView(_player, xPixel, yPixel, !centered, instant);
		}
		void jjPLAYER::cameraFreezeBF(bool xUnfreeze, float yPixel, bool centered, bool instant) {
			if (_player == nullptr) { return; }
			_levelScriptLoader->_levelHandler->OverrideCameraView(_player, xUnfreeze ? INFINITY : NAN, yPixel, !centered, instant);
		}
		void jjPLAYER::cameraFreezeFB(float xPixel, bool yUnfreeze, bool centered, bool instant) {
			if (_player == nullptr) { return; }
			_levelScriptLoader->_levelHandler->OverrideCameraView(_player, xPixel, yUnfreeze ? INFINITY : NAN, !centered, instant);
		}
		void jjPLAYER::cameraFreezeBB(bool xUnfreeze, bool yUnfreeze, bool centered, bool instant) {
			if (_player == nullptr) { return; }
			_levelScriptLoader->_levelHandler->OverrideCameraView(_player, xUnfreeze ? INFINITY : NAN, yUnfreeze ? INFINITY : NAN, !centered, instant);
		}
		void jjPLAYER::cameraUnfreeze(bool instant) {
			if (_player == nullptr) { return; }
			_levelScriptLoader->_levelHandler->OverrideCameraView(_player, INFINITY, INFINITY, false, instant);
		}
		// Extended: STRING::Size as a scale of the level text, by JJ2's fonts' widths (measured: "Hello World" is 105
		// pixels SMALL (1), 151 MEDIUM (0), 283 LARGE (2)); shown to this player only
		static float LevelTextScale(std::uint32_t size) {
			return (size == 0 ? 1.44f : size == 2 ? 2.7f : 1.0f);
		}
		void jjPLAYER::showText(const String& text, std::uint32_t size) {
			if (_player == nullptr) { return; }
			// Input string must be recoded in Legacy context
			auto recodedText = Compatibility::JJ2Strings::RecodeString(text);
			_levelScriptLoader->_levelHandler->ShowLevelText(recodedText, _player, LevelTextScale(size));
		}
		void jjPLAYER::showTextByID(std::uint32_t textID, std::uint32_t offset, std::uint32_t size) {
			if (_player == nullptr) { return; }
			auto text = _levelScriptLoader->_levelHandler->GetLevelText(textID, offset, '|');
			_levelScriptLoader->_levelHandler->ShowLevelText(text, _player, LevelTextScale(size));
		}

		// Extended: read from what the player stands on, so it ends when the player leaves the platform
		std::int32_t jjPLAYER::get_platform() const {
			if (_player == nullptr) { return {}; }
			auto* platform = runtime_cast<ScriptLegacyObject>(_player->GetCarryingObject());
			return (platform != nullptr ? platform->GetObject()->objectID : 0);
		}
		std::int32_t jjPLAYER::set_platform(std::int32_t value) {
			if (_player == nullptr) { return {}; }
			if (value == 0) {
				_player->CancelCarryingObject();
			}
			return value;
		}

		// Extended: FLIGHT::NONE 0, FLYCARROT 1, AIRBOARD -1 are the player's modifier
		std::uint32_t jjPLAYER::get_fly() const {
			if (_player == nullptr) { return {}; }
			switch (_player->GetModifier()) {
				case Actors::Player::Modifier::Airboard: return (std::uint32_t)-1;
				case Actors::Player::Modifier::Copter:
				case Actors::Player::Modifier::LizardCopter: return 1;
				default: return 0;
			}
		}
		std::uint32_t jjPLAYER::set_fly(std::uint32_t value) {
			if (_player == nullptr) { return {}; }
			_player->SetModifier(value == 0 ? Actors::Player::Modifier::None
				: (value == (std::uint32_t)-1 ? Actors::Player::Modifier::Airboard : Actors::Player::Modifier::Copter));
			return value;
		}

		std::int32_t jjPLAYER::fireBulletDirection(std::uint8_t gun, bool depleteAmmo, bool requireAmmo, std::uint32_t direction) {
			return _levelScriptLoader->FirePlayerBullet(_player, gun, depleteAmmo, requireAmmo, direction, nullptr);
		}
		std::int32_t jjPLAYER::fireBulletAngle(std::uint8_t gun, bool depleteAmmo, bool requireAmmo, float angle) {
			if (_player == nullptr) { return {}; }
			return _levelScriptLoader->FirePlayerBullet(_player, gun, depleteAmmo, requireAmmo, dirCURRENT, &angle);
		}

		// Extended: JJ2+ cameraX/Y are the view's top-left corner; GetCameraPos() is its centre
		float jjPLAYER::get_cameraX() const {
			if (_player == nullptr) { return {}; }
			auto* lh = _levelScriptLoader->_levelHandler;
			return lh->GetCameraPos(_player).X - (float)(lh->GetViewSize().X / 2);
		}
		float jjPLAYER::get_cameraY() const {
			if (_player == nullptr) { return {}; }
			auto* lh = _levelScriptLoader->_levelHandler;
			return lh->GetCameraPos(_player).Y - (float)(lh->GetViewSize().Y / 2);
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		std::int32_t jjPLAYER::get_deaths() const {
			noop();
			return 0;
		}

		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		bool jjPLAYER::get_isJailed() const {
			noop();
			return false;
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		bool jjPLAYER::get_isZombie() const {
			noop();
			return false;
		}
		std::int32_t jjPLAYER::get_lrsLives() const {
			// not in a Last Rabbit Standing game
			return -1;
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		std::int32_t jjPLAYER::get_roasts() const {
			noop();
			return 0;
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		std::int32_t jjPLAYER::get_laps() const {
			noop();
			return 0;
		}
		std::int32_t jjPLAYER::get_lapTimeCurrent() const {
			// TODO: laps in races; outside of one the first lap runs from the level's start
			return _levelScriptLoader->GetGameTicks();
		}
		std::int32_t jjPLAYER::get_lapTimes(std::uint32_t index) const {
			// no lap finished
			return -1;
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		std::int32_t jjPLAYER::get_lapTimeBest() const {
			noop();
			return 0;
		}
		// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
		bool jjPLAYER::get_isAdmin() const {
			noop();
			return false;
		}
		bool jjPLAYER::hasPrivilege(const String& privilege, std::uint32_t moduleID) const {
			// TODO: online privileges; a local game's players have all of them
			return true;
		}

		bool jjPLAYER::doesCollide(const jjOBJ* object, bool always) const {
			if (_player == nullptr) { return {}; }
			// Extended: the object's frame against the player's hitbox (Resurrection draws the player from its own
			// animations, not JJ2's frames); about eight common pixels, one when `always`; the handling plays no part
			if (object == nullptr) {
				return false;
			}
			auto& table = _levelScriptLoader->GetAnimTable();
			const jjANIMFRAME* frame = table.GetFrame(object->curFrame);
			const AABBf& b = _player->AABBInner;
			return (frame != nullptr && frame->doesCollideBox((std::int32_t)object->xPos, (std::int32_t)object->yPos, object->direction,
				(std::int32_t)b.L, (std::int32_t)b.T, (std::int32_t)b.R, (std::int32_t)b.B, always));
		}
		int jjPLAYER::getObjectHitForce(const jjOBJ* target) const {
			if (_player == nullptr) { return {}; }
			return _levelScriptLoader->GetObjectHitForce(_player, target);
		}
		bool jjPLAYER::objectHit(jjOBJ* target, std::int32_t force, std::uint32_t playerHandling) {
			return (target != nullptr && _levelScriptLoader->ObjectHitByPlayer(target, this, force, playerHandling));
		}
		// Extended: JJ2+'s rules (not the same player, not in Single Player or Cooperative, not a team-mate without
		// friendly fire). Roast Tag's and Pestilence's own rules wait for the server stage.
		bool jjPLAYER::isEnemy(const jjPLAYER* victim) const {
			if (victim == nullptr || victim->_player == _player) {
				return false;
			}
			std::int32_t mode = _levelScriptLoader->gameMode;
			if (mode == 0 || mode == 1) {
				return false;
			}
			return !(team == victim->team && !_levelScriptLoader->checkedFriendlyFire);
		}

		void jjPLAYER::FillDraw(jjPLAYERDRAW& d) {
			std::int32_t inv = get_invincibility(), blink = get_blink();
			std::int32_t shield = get_shieldType(), shieldTime = get_shieldTime();
			bool antiGrav = get_antiGrav();
			bool airboard = ((std::int32_t)get_fly() == -1);
			std::uint32_t lightType = get_lightType();
			std::int8_t light = get_light();
			std::uint32_t curFrame = get_curFrame();
			bool fast = (std::abs(get_xSpeed()) >= 4.0f);
			bool isFrozen = (frozen != 0), left = false, sugar = false, flare = false;
			if (_player != nullptr) {
				isFrozen = isFrozen || _player->_frozenTimeLeft > 0.0f;
				left = _player->IsFacingLeft();
				sugar = (_player->_sugarRushLeft > 0.0f);
				flare = (_player->_weaponFlareTime > 0.0f);
			}
			d.TrailLeft = (fast ? 45 : std::max(d.TrailLeft - 1, 0));
			// blinking: hidden 5 ticks of each 9 (JJ2+ measured: blink % 9 in 0, 5..8); a negative invincibility
			// counts the same way here (JJ2+ times that part by the screen frames)
			std::int32_t b = (blink > 0 ? blink : inv < 0 ? -inv : 0);
			d.name = false;
			d.sprite = (b <= 0 || (b % 9 >= 1 && b % 9 <= 4));
			d.sugarRush = sugar;
			d.gunFlash = flare;
			d.invincibility = (inv > 0);
			d.trail = (d.TrailLeft > 0);
			d.morphingExplosions = (MorphLeft > 0);
			d.airboardBouncingMotion = airboard;
			d.airboardPuff = airboard;
			// the player's own (JJ2+ measured), frozen drawn as SPRITE::FROZEN
			d.spriteMode = (isFrozen ? 16 : (std::int32_t)get_spriteMode());
			d.spriteParam = get_spriteParam();
			d.lightType = (std::int32_t)lightType;
			d.light = light;
			d.layer = 4;
			d.curFrame = curFrame;
			d.angle = 0;
			d.xOffset = 0.0f;
			d.yOffset = 0.0f;
			d.xScale = (left ? -1.0f : 1.0f);
			d.yScale = (antiGrav ? -1.0f : 1.0f);
			d.flag = -1;
			d.Owner = this;
			d.Shields = (shield > 0 && shield < 32 && shieldTime > -128 ? (1u << shield) : 0);
		}

		std::int8_t jjPLAYER::get_direction() const {
			if (_player == nullptr) { return direction; }
			return (_player->IsFacingLeft() ? -1 : 1);
		}
		std::int8_t jjPLAYER::set_direction(std::int8_t value) {
			direction = value;
			if (_player != nullptr) {
				_player->SetFacingLeft(value < 0);
			}
			return value;
		}

		std::uint32_t jjPLAYER::get_setID() const {
			// the character's animation set: JJ2+'s CHAR values are the set numbers
			return get_charCurr();
		}
		std::uint16_t jjPLAYER::get_curAnim() const {
			// Extended: the animation of the player's set its current converted animation came from (JJ2RabbitAnims.h);
			// one only Resurrection has (ledge climbing, ...) leaves the number at the last one that matched
			// (a running transition is what is shown, as Rust's `active_animation`)
			const GraphicResource* shown = (_player == nullptr ? nullptr :
				_player->_currentTransition != nullptr ? _player->_currentTransition : _player->_currentAnimation);
			if (shown != nullptr && shown->Jj2Set != 0) {
				auto& table = _levelScriptLoader->GetAnimTable();
				_shownAnim = (std::uint16_t)(table.GetFirstAnim(shown->Jj2Set) + shown->Jj2Anim);
				_shownFrame = (std::uint8_t)std::max(_player->_renderer.CurrentFrame, 0);
			}
			return _shownAnim;
		}
		std::uint32_t jjPLAYER::get_curFrame() const {
			std::uint16_t anim = get_curAnim();
			return (anim == 0 ? 0 : _levelScriptLoader->GetAnimTable().GetCurFrame(anim, _shownFrame));
		}
		std::uint8_t jjPLAYER::get_frameID() const {
			get_curAnim();
			return _shownFrame;
		}

		void jjPLAYER::SyncPropertiesToBackingStore() {
			if (_player == nullptr) { return; }
			// TODO: the other plain properties
			_backingStoreDirty = true;

			lives = _player->_lives;
			direction = (_player->IsFacingLeft() ? -1 : 1);	// Extended
		}
		void jjPLAYER::SyncPropertiesFromBackingStore() {
			if (_player == nullptr) { return; }
			// TODO
			if (!_backingStoreDirty) {
				return;
			}

			if (lives != _player->_lives) {
				LOGW("SYNC");
			}

			lives = _player->_lives;
		}

		jjPIXELMAP::jjPIXELMAP() : _refCount(1) {
		}
		jjPIXELMAP::~jjPIXELMAP() {
		}

		namespace
		{
			constexpr std::uint16_t TileIsFlippedX = 0x1000, TileIsFlippedY = 0x2000;

			// Extended: a pixel of a tile as scripts number it (with the bits for flipped and animated ones)
			template<class T>
			void FlipTile(T* pixels, std::uint16_t tileID) {
				if (tileID & TileIsFlippedX) {
					for (std::int32_t y = 0; y < 32; y++) {
						std::reverse(&pixels[y * 32], &pixels[y * 32] + 32);
					}
				}
				if (tileID & TileIsFlippedY) {
					for (std::int32_t y = 0; y < 16; y++) {
						std::swap_ranges(&pixels[y * 32], &pixels[y * 32] + 32, &pixels[(31 - y) * 32]);
					}
				}
			}

			// Extended: pastes the tiles of a layer into a pixel map, whose corner is at `left`, `top` of it
			void PasteLayer(std::vector<std::uint8_t>& pixels, std::uint32_t left, std::uint32_t top, std::uint32_t width, std::uint32_t height, std::int32_t layerIndex) {
				auto* tileMap = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetLevelHandler()->TileMap();
				if (tileMap == nullptr || layerIndex < 0) {
					return;
				}
				std::uint8_t tile[32 * 32];
				for (std::uint32_t ty = top / 32; ty <= (top + height - 1) / 32; ty++) {
					for (std::uint32_t tx = left / 32; tx <= (left + width - 1) / 32; tx++) {
						std::uint16_t id = tileMap->GetTile(layerIndex, (std::int32_t)tx, (std::int32_t)ty);
						if (id == 0) {
							continue;
						}
						tileMap->GetTilePicture(jjGetStaticTile(id) & 0xFFF, tile);
						FlipTile(tile, id);
						for (std::uint32_t i = 0; i < 32 * 32; i++) {
							std::uint32_t x = tx * 32 + i % 32 - left, y = ty * 32 + i / 32 - top;
							if (x < width && y < height) {
								pixels[(std::size_t)y * width + x] = tile[i];
							}
						}
					}
				}
			}
		}

		jjPIXELMAP* jjPIXELMAP::CreateFromTile(std::uint16_t tileID) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

			void* mem = asAllocMem(sizeof(jjPIXELMAP));
			auto* result = new(mem) jjPIXELMAP();
			result->SetSize(32, 32);
			if (auto* tileMap = owner->GetLevelHandler()->TileMap()) {
				tileMap->GetTilePicture(jjGetStaticTile(tileID) & 0xFFF, result->_pixels.data());
				FlipTile(result->_pixels.data(), tileID);
			}
			return result;
		}
		jjPIXELMAP* jjPIXELMAP::CreateFromSize(std::uint32_t width, std::uint32_t height) {

			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

			void* mem = asAllocMem(sizeof(jjPIXELMAP));
			auto* result = new(mem) jjPIXELMAP();
			result->SetSize(width, height);
			return result;
		}
		jjPIXELMAP* jjPIXELMAP::CreateFromFrame(const jjANIMFRAME* animFrame) {
			void* mem = asAllocMem(sizeof(jjPIXELMAP));
			auto* result = new(mem) jjPIXELMAP();
			if (animFrame != nullptr && animFrame->width > 0 && animFrame->height > 0) {
				result->SetSize(animFrame->width, animFrame->height);
				const auto& pixels = animFrame->GetPixels();
				std::copy(pixels.begin(), pixels.end(), result->_pixels.begin());
			}
			return result;
		}
		jjPIXELMAP* jjPIXELMAP::CreateFromLayer(std::uint32_t left, std::uint32_t top, std::uint32_t width, std::uint32_t height, std::uint32_t layer) {

			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

			void* mem = asAllocMem(sizeof(jjPIXELMAP));
			auto* result = new(mem) jjPIXELMAP();
			result->SetSize(width, height);
			if (result->width != 0 && result->height != 0) {
				auto* tileMap = owner->GetLevelHandler()->TileMap();
				std::vector<std::uint8_t> pixels(result->_pixels.size());
				PasteLayer(pixels, left, top, width, height, tileMap != nullptr ? owner->MapScriptLayer((std::int32_t)layer) : -1);
				std::copy(pixels.begin(), pixels.end(), result->_pixels.begin());
			}
			return result;
		}
		jjPIXELMAP* jjPIXELMAP::CreateFromLayerObject(std::uint32_t left, std::uint32_t top, std::uint32_t width, std::uint32_t height, const jjLAYER* layer) {

			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

			void* mem = asAllocMem(sizeof(jjPIXELMAP));
			auto* result = new(mem) jjPIXELMAP();
			result->SetSize(width, height);
			if (result->width != 0 && result->height != 0 && layer != nullptr) {
				std::vector<std::uint8_t> pixels(result->_pixels.size());
				PasteLayer(pixels, left, top, width, height, layer->GetLayerIndex());
				std::copy(pixels.begin(), pixels.end(), result->_pixels.begin());
			}
			return result;
		}
		jjPIXELMAP* jjPIXELMAP::CreateFromTexture(std::uint32_t animFrame) {

			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

			void* mem = asAllocMem(sizeof(jjPIXELMAP));
			auto* result = new(mem) jjPIXELMAP();
			result->SetSize(256, 256);
			return result;
		}
		jjPIXELMAP* jjPIXELMAP::CreateFromFilename(const String& filename, const jjPAL* palette, std::uint8_t threshold) {
			// JJ2+: a PNG, 1x1 when it can't be read (st158); Extended: any picture file, its first frame
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

			void* mem = asAllocMem(sizeof(jjPIXELMAP));
			auto* result = new(mem) jjPIXELMAP();
			Images::Animation an;
			if (!ReadScriptPicture(filename, an)) {
				result->SetSize(1, 1);
				return result;
			}
			std::uint8_t pal[256][3];
			PaletteColors(palette != nullptr ? *palette : owner->GetScriptPalette(), pal);
			const Images::Image& img = an.Frames[0];
			std::vector<std::uint8_t> px = Images::ToIndices(img, threshold, [&](std::uint8_t r, std::uint8_t g, std::uint8_t b) { return NearestColor(pal, r, g, b); });
			result->SetSize(img.W, img.H);
			std::memcpy(result->_pixels.data(), px.data(), px.size());
			return result;
		}

		void jjPIXELMAP::AddRef()
		{
			_refCount++;
		}

		void jjPIXELMAP::Release()
		{
			if (--_refCount == 0) {
				this->~jjPIXELMAP();
				asFreeMem(this);
			}
		}

		// Assignment operator
		jjPIXELMAP& jjPIXELMAP::operator=(const jjPIXELMAP& o)
		{
			// Copy only the content, not the script proxy class
			width = o.width;
			height = o.height;
			_pixels.assign(o._pixels.begin(), o._pixels.end());
			return *this;
		}

		std::uint8_t& jjPIXELMAP::GetPixel(std::uint32_t x, std::uint32_t y) {
			if (x < width && y < height) {
				return _pixels[(std::size_t)y * width + x];
			}
			_dummyPixel = 0;
			return _dummyPixel;
		}

		void jjPIXELMAP::SetSize(std::uint32_t newWidth, std::uint32_t newHeight) {
			// Extended: a script asking for more than any image needs gets an empty map
			if (newWidth > 16384 || newHeight > 16384 || (std::uint64_t)newWidth * newHeight > 16 * 1024 * 1024) {
				newWidth = newHeight = 0;
			}
			width = newWidth;
			height = newHeight;
			_pixels.assign((std::size_t)newWidth * newHeight, 0);
		}

		jjPIXELMAP& jjPIXELMAP::crop(std::uint32_t left, std::uint32_t top, std::uint32_t newWidth, std::uint32_t newHeight) {
			if (newWidth != 0 && newHeight != 0 && (std::uint64_t)left + newWidth <= width && (std::uint64_t)top + newHeight <= height) {
				for (std::uint32_t y = 0; y < newHeight; y++) {
					std::memmove(&_pixels[(std::size_t)y * newWidth], &_pixels[(std::size_t)(top + y) * width + left], newWidth);
				}
				_pixels.resize((std::size_t)newWidth * newHeight);
				width = newWidth;
				height = newHeight;
			}
			return *this;
		}

		jjPIXELMAP& jjPIXELMAP::addBorders(std::int32_t left, std::int32_t top, std::int32_t right, std::int32_t bottom, std::uint8_t color) {
			std::int64_t newWidth = (std::int64_t)width + left + right, newHeight = (std::int64_t)height + top + bottom;
			std::int64_t cutX = -(std::int64_t)std::min(left, 0) - std::min(right, 0), cutY = -(std::int64_t)std::min(top, 0) - std::min(bottom, 0);
			if (newWidth <= 0 || newHeight <= 0 || cutX > width || cutY > height || newWidth > 16384 || newHeight > 16384 || newWidth * newHeight > 16 * 1024 * 1024) {
				return *this;
			}
			SmallVector<std::uint8_t, 0> old = std::move(_pixels);
			std::uint32_t oldWidth = width, oldHeight = height;
			width = (std::uint32_t)newWidth;
			height = (std::uint32_t)newHeight;
			_pixels.assign((std::size_t)width * height, color);
			for (std::uint32_t y = 0; y < height; y++) {
				for (std::uint32_t x = 0; x < width; x++) {
					std::int64_t fromX = (std::int64_t)x - left, fromY = (std::int64_t)y - top;
					if (fromX >= 0 && fromX < oldWidth && fromY >= 0 && fromY < oldHeight) {
						_pixels[(std::size_t)y * width + x] = old[(std::size_t)fromY * oldWidth + (std::size_t)fromX];
					}
				}
			}
			return *this;
		}

		jjPIXELMAP& jjPIXELMAP::flip(std::int32_t direction) {
			// SPRITE::FLIPH -1, SPRITE::FLIPV 64, SPRITE::FLIPHV -65
			bool flipX = (direction < 0), flipY = (direction == 64 || direction == -65);
			for (std::uint32_t y = 0; y < height && flipX; y++) {
				std::reverse(&_pixels[(std::size_t)y * width], &_pixels[(std::size_t)y * width] + width);
			}
			for (std::uint32_t y = 0; y < height / 2 && flipY; y++) {
				std::swap_ranges(&_pixels[(std::size_t)y * width], &_pixels[(std::size_t)y * width] + width, &_pixels[(std::size_t)(height - 1 - y) * width]);
			}
			return *this;
		}

		jjPIXELMAP& jjPIXELMAP::rotate() {
			SmallVector<std::uint8_t, 0> old = std::move(_pixels);
			std::uint32_t oldWidth = width, oldHeight = height;
			width = oldHeight;
			height = oldWidth;
			_pixels.assign((std::size_t)width * height, 0);
			for (std::uint32_t y = 0; y < height; y++) {
				for (std::uint32_t x = 0; x < width; x++) {
					_pixels[(std::size_t)y * width + x] = old[(std::size_t)(oldHeight - 1 - x) * oldWidth + y];
				}
			}
			return *this;
		}

		jjPIXELMAP& jjPIXELMAP::recolor(const CScriptArray& mapping) {
			for (auto& pixel : _pixels) {
				if (pixel < mapping.GetSize()) {
					pixel = *(const std::uint8_t*)mapping.At(pixel);
				}
			}
			return *this;
		}

		jjPIXELMAP& jjPIXELMAP::resize(std::uint32_t newWidth, std::uint32_t newHeight) {
			if (newWidth == 0 || newHeight == 0 || width == 0 || height == 0 || newWidth > 16384 || newHeight > 16384 || (std::uint64_t)newWidth * newHeight > 16 * 1024 * 1024) {
				return *this;
			}
			SmallVector<std::uint8_t, 0> old = std::move(_pixels);
			_pixels.assign((std::size_t)newWidth * newHeight, 0);
			for (std::uint32_t y = 0; y < newHeight; y++) {
				for (std::uint32_t x = 0; x < newWidth; x++) {
					_pixels[(std::size_t)y * newWidth + x] = old[(std::size_t)((std::uint64_t)y * height / newHeight) * width + (std::size_t)((std::uint64_t)x * width / newWidth)];
				}
			}
			width = newWidth;
			height = newHeight;
			return *this;
		}

		jjPIXELMAP& jjPIXELMAP::trim(std::uint8_t color) {
			std::uint32_t left, top, right, bottom;
			return trimOut(left, top, right, bottom, color);
		}

		jjPIXELMAP& jjPIXELMAP::trimOut(std::uint32_t& left, std::uint32_t& top, std::uint32_t& right, std::uint32_t& bottom, std::uint8_t color) {
			std::uint32_t oldWidth = width, oldHeight = height;
			std::uint32_t minX = width, minY = height, maxX = 0, maxY = 0;
			for (std::uint32_t y = 0; y < height; y++) {
				for (std::uint32_t x = 0; x < width; x++) {
					if (_pixels[(std::size_t)y * width + x] != color) {
						minX = std::min(minX, x);
						maxX = std::max(maxX, x);
						minY = std::min(minY, y);
						maxY = std::max(maxY, y);
					}
				}
			}
			if (minX > maxX || minY > maxY) {
				minX = minY = maxX = maxY = 0;	// Nothing else in it: a single pixel remains
			}
			crop(minX, minY, maxX - minX + 1, maxY - minY + 1);
			left = minX;
			top = minY;
			right = (oldWidth != 0 ? oldWidth - 1 - maxX : 0);
			bottom = (oldHeight != 0 ? oldHeight - 1 - maxY : 0);
			return *this;
		}

		bool jjPIXELMAP::saveToTexture(jjLAYER* layer) const {
			// As JJ2+ 6.6d: any layer takes it (only a textured one shows it), and its texture reads TEXTURE::CUSTOM
			if (width != 256 || height != 256) {
				return false;
			}
			jjLAYER* background = nullptr;
			if (layer == nullptr) {
				layer = background = jjLAYER::get_jjLayers(8);
			}
			layer->SetCustomTexture();
			if (layer->GetLayerIndex() >= 0) {
				if (auto* tileMap = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetLevelHandler()->TileMap()) {
					tileMap->SetCustomTexture(layer->GetLayerIndex(), _pixels.data());
				}
			}
			if (background != nullptr) {
				background->Release();
			}
			return true;
		}

		bool jjPIXELMAP::saveToTile(std::uint16_t tileID, bool hFlip) const {
			if (width != 32 || height != 32 || (tileID & 0xFFF) == 0) {
				return false;
			}
			if ((tileID & TileIsFlippedX) != 0 && !hFlip) {
				// JJ2 keeps the flipped picture of a tile apart, here they always look the same
				return true;
			}
			std::uint8_t pixels[32 * 32];
			std::copy(_pixels.begin(), _pixels.end(), pixels);
			FlipTile(pixels, tileID & TileIsFlippedY);
			if (auto* tileMap = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetLevelHandler()->TileMap()) {
				tileMap->PaintTile(tileID & 0xFFF, pixels);
			}
			return true;
		}
		bool jjPIXELMAP::saveToFrame(jjANIMFRAME* frame) const {
			if (frame == nullptr || width > 4096 || height > 4096) {
				return false;
			}
			frame->SetPixels(std::vector<std::uint8_t>(_pixels.begin(), _pixels.end()), (std::int32_t)width, (std::int32_t)height);
			return true;
		}
		bool jjPIXELMAP::saveToFile(const String& filename, const jjPAL& palette) const {
			return saveToFileAs(filename, -1, palette);
		}
		bool jjPIXELMAP::saveToFileAs(const String& filename, std::int32_t format, const jjPAL& palette) const {
			// JJ2+: an 8-bit PNG with the palette, the extension made ".png" (st158); Extended: any IMAGE::Format
			if (width == 0 || height == 0) {
				return false;
			}
			std::uint8_t pal[256][3];
			PaletteColors(palette, pal);
			std::vector<std::vector<std::uint8_t>> frames(1, std::vector<std::uint8_t>(_pixels.begin(), _pixels.end()));
			Images::Frames f = { width, height, &frames, pal, 10 };
			return SaveScriptPicture(filename, format, f);
		}

		jjMASKMAP::jjMASKMAP() : _refCount(1) {
		}
		jjMASKMAP::~jjMASKMAP() {
		}

		jjMASKMAP* jjMASKMAP::CreateFromBool(bool filled) {

			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

			void* mem = asAllocMem(sizeof(jjMASKMAP));
			auto* result = new(mem) jjMASKMAP();
			std::fill(std::begin(result->_mask), std::end(result->_mask), filled);
			return result;
		}
		jjMASKMAP* jjMASKMAP::CreateFromTile(std::uint16_t tileID) {

			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

			void* mem = asAllocMem(sizeof(jjMASKMAP));
			auto* result = new(mem) jjMASKMAP();
			if (auto* tileMap = owner->GetLevelHandler()->TileMap()) {
				std::uint8_t mask[32 * 32];
				tileMap->GetTileMaskPixels(jjGetStaticTile(tileID) & 0xFFF, mask);
				FlipTile(mask, tileID);
				std::copy(std::begin(mask), std::end(mask), result->_mask);
			}
			return result;
		}

		void jjMASKMAP::AddRef()
		{
			_refCount++;
		}

		void jjMASKMAP::Release()
		{
			if (--_refCount == 0) {
				this->~jjMASKMAP();
				asFreeMem(this);
			}
		}

		jjMASKMAP& jjMASKMAP::operator=(const jjMASKMAP& o)
		{
			// Copy only the content, not the script proxy class
			std::copy(std::begin(o._mask), std::end(o._mask), _mask);
			return *this;
		}

		bool& jjMASKMAP::GetPixel(std::uint32_t x, std::uint32_t y) {
			if (x < 32 && y < 32) {
				return _mask[y * 32 + x];
			}
			_dummyPixel = false;
			return _dummyPixel;
		}

		bool jjMASKMAP::save(std::uint16_t tileID, bool hFlip) const {
			if ((tileID & 0xFFF) == 0) {
				return false;
			}
			if ((tileID & TileIsFlippedX) != 0 && !hFlip) {
				return true;
			}
			std::uint8_t mask[32 * 32];
			std::copy(std::begin(_mask), std::end(_mask), mask);
			FlipTile(mask, tileID & TileIsFlippedY);
			if (auto* tileMap = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetLevelHandler()->TileMap()) {
				tileMap->OverrideTileMask(tileID & 0xFFF, mask);
			}
			return true;
		}

		// A layer repeated sideways is stored often enough to fill whole words of four tiles
		static std::int32_t RealLayerWidth(std::int32_t width, bool repeated) {
			return (width % 4 == 0 || !repeated ? width : width * (width % 4 == 2 ? 2 : 4));
		}

		jjLAYER::jjLAYER() : _refCount(1) {
		}
		jjLAYER::~jjLAYER() {
		}

		jjLAYER* jjLAYER::CreateFromSize(std::uint32_t width, std::uint32_t height) {
			// As in JJ2+ 6.6d: 8x8 if one of them makes no sense
			if (width < 1 || width > 1023 || height < 1 || height > 1023) {
				width = height = 8;
			}
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			return owner->CreateLayer((std::int32_t)width, (std::int32_t)height);
		}
		jjLAYER* jjLAYER::CreateCopy(jjLAYER* other) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto* tileMap = owner->GetLevelHandler()->TileMap();
			if (other == nullptr || tileMap == nullptr) {
				return owner->CreateLayer(8, 8);
			}
			jjLAYER* layer = owner->CreateLayer(std::max(other->width, 1), std::max(other->height, 1));
			*layer = *other;		// copies the public fields (operator= leaves _refCount/_layerIndex intact)
			if (layer->SpeedModeX == 1 && layer->SpeedModeY == 1) {
				layer->SpeedModeX = layer->SpeedModeY = 0;
			}
			tileMap->CopyLayerTiles(other->_layerIndex, layer->_layerIndex);
			owner->PushLayerProperties(layer, true);
			return layer;
		}

		void jjLAYER::AddRef()
		{
			_refCount++;
		}

		void jjLAYER::Release()
		{
			if (--_refCount == 0) {
				this->~jjLAYER();
				asFreeMem(this);
			}
		}

		jjLAYER& jjLAYER::operator=(const jjLAYER& o)
		{
			// Copy the public data only; _refCount stays ours and _layerIndex stays unset (a copy is a standalone layer,
			// not bound to the engine, so writes to it don't affect the level)
			width = o.width; widthReal = o.widthReal; widthRounded = o.widthRounded; height = o.height;
			xSpeed = o.xSpeed; ySpeed = o.ySpeed; xAutoSpeed = o.xAutoSpeed; yAutoSpeed = o.yAutoSpeed;
			xOffset = o.xOffset; yOffset = o.yOffset;
			xInnerSpeed = o.xInnerSpeed; yInnerSpeed = o.yInnerSpeed;
			xInnerAutoSpeed = o.xInnerAutoSpeed; yInnerAutoSpeed = o.yInnerAutoSpeed;
			rotationAngle = o.rotationAngle; rotationRadiusMultiplier = o.rotationRadiusMultiplier;
			tileHeight = o.tileHeight; tileWidth = o.tileWidth; limitVisibleRegion = o.limitVisibleRegion;
			hasTileMap = o.hasTileMap; hasTiles = o.hasTiles;
			SpeedModeX = o.SpeedModeX; SpeedModeY = o.SpeedModeY;
			textureSurface = o.textureSurface; _textureStyle = o._textureStyle; _texture = o._texture;
			textureParams = o.textureParams;
			return *this;
		}

		// Only the sprite layer has collision masks in this engine, as with the global functions
		bool jjLAYER::maskedPixel(std::int32_t xPixel, std::int32_t yPixel) const {
			return jjMaskedPixel(xPixel, yPixel);
		}
		bool jjLAYER::maskedHLine(std::int32_t xPixel, std::int32_t lineLength, std::int32_t yPixel) const {
			return jjMaskedHLine(xPixel, lineLength, yPixel);
		}
		bool jjLAYER::maskedVLine(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength) const {
			return jjMaskedVLine(xPixel, yPixel, lineLength);
		}
		std::int32_t jjLAYER::maskedTopVLine(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength) const {
			return jjMaskedTopVLine(xPixel, yPixel, lineLength);
		}

		jjLAYER* jjLAYER::get_jjLayers(std::int32_t index) {
			// Returns the persistent proxy bound to engine layer `index` (already AddRef'd for the script); the loader
			// pushes the proxy's writable fields into the engine layer every frame
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			// Extended: `index` is JJ2's layer number (1-8), not the engine's; others wrap around
			jjLAYER* layer = owner->GetLayerProxy(owner->MapScriptLayer(((index - 1) & 7) + 1));
			if (layer == nullptr) {
				// No level: hand back an empty standalone layer rather than null so scripts don't crash
				void* mem = asAllocMem(sizeof(jjLAYER));
				layer = new(mem) jjLAYER();
			}
			return layer;
		}

		std::uint32_t jjLAYER::get_spriteMode() const {
			return _spriteMode;
		}
		std::uint32_t jjLAYER::set_spriteMode(std::uint32_t value) {
			_spriteMode = value;
			return value;
		}
		std::uint8_t jjLAYER::get_spriteParam() const {
			return _spriteParam;
		}
		std::uint8_t jjLAYER::set_spriteParam(std::uint8_t value) {
			_spriteParam = value;
			return value;
		}

		void jjLAYER::setXSpeed(float newspeed, bool newSpeedIsAnAutoSpeed) const {
			// const_cast: registered const, but it mutates the proxy fields the loader syncs to the engine each frame
			jjLAYER* self = const_cast<jjLAYER*>(this);
			if (newSpeedIsAnAutoSpeed) {
				self->xAutoSpeed = newspeed;
			} else {
				self->xSpeed = newspeed;
			}
		}
		void jjLAYER::setYSpeed(float newspeed, bool newSpeedIsAnAutoSpeed) const {
			jjLAYER* self = const_cast<jjLAYER*>(this);
			if (newSpeedIsAnAutoSpeed) {
				self->yAutoSpeed = newspeed;
			} else {
				self->ySpeed = newspeed;
			}
		}
		Vector2f jjLAYER::GetViewPosition(const jjPLAYER* play) const {
			// Where the layer is drawn in that player's view (JJ2+: -160, -140 for a layer of speed 0 at 640x480)
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto levelHandler = owner->GetLevelHandler();
			Actors::Player* player = (play != nullptr ? play->_player : nullptr);
			Vector2f camera = levelHandler->GetCameraPos(player);
			Vector2i view = levelHandler->GetViewSize();
			auto tileMap = levelHandler->TileMap();
			// As JJ2+ 6.6d (st181-st183): 0, 0 until the first frame is drawn (it gives where the layer was last drawn,
			// and nothing is drawn before the first onMain() has run), and always for layer 8 (the background, drawn
			// apart from the other seven, textured or not)
			if (owner->GetGameTicks() < 2 || (tileMap != nullptr && _layerIndex >= 0 && _layerIndex == tileMap->MapJJ2Layer(8))) {
				return Vector2f(0.0f, 0.0f);
			}
			if (tileMap == nullptr || _layerIndex < 0 || view.X <= 0 || view.Y <= 0) {
				return Vector2f(camera.X * xSpeed + xOffset, camera.Y * ySpeed + yOffset);
			}
			owner->PushLayerProperties(const_cast<jjLAYER*>(this), false);
			Rectf rect(camera.X - view.X * 0.5f, camera.Y - view.Y * 0.5f, (float)view.X, (float)view.Y);
			return tileMap->GetLayerPosition(_layerIndex, rect);
		}
		float jjLAYER::getXPosition(const jjPLAYER* play) const {
			return GetViewPosition(play).X;
		}
		float jjLAYER::getYPosition(const jjPLAYER* play) const {
			return GetViewPosition(play).Y;
		}

		std::int32_t jjLAYER::GetTextureMode() const {
			return _textureStyle;
		}
		void jjLAYER::SetTextureMode(std::int32_t value) {
			_textureStyle = value;
		}
		std::int32_t jjLAYER::GetTexture() const {
			return _texture;
		}
		void jjLAYER::SetTexture(std::int32_t value) {
			// As JJ2+ 6.6d: only the named textures can be written, anything else (TEXTURE::CUSTOM too) changes nothing
			if (value < 0 || value > LastTexture) {
				return;
			}
			_texture = value;
			// Only the level's own tiles are drawn for a named texture: the picture of makeTexture() goes
			if (_layerIndex >= 0) {
				if (auto* tileMap = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetLevelHandler()->TileMap()) {
					tileMap->SetCustomTexture(_layerIndex, nullptr);
				}
			}
		}

		jjLAYER* jjLAYER::GetMlleLayer(const String& name) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			owner->MapScriptLayer(4);
			auto* data = owner->GetOriginalData();
			if (data != nullptr) {
				// (two layers of one name: MLLE keeps the last one)
				const Compatibility::JJ2OriginalData::Layer* found = nullptr;
				for (const auto& layer : data->Layers) {
					if (layer.Name == name && !name.empty() && (found == nullptr || layer.Order > found->Order)) {
						found = &layer;
					}
				}
				if (found != nullptr) {
					return owner->GetLayerProxy(found->Index);
				}
			}
			return nullptr;
		}
		CScriptArray* jjLAYER::jjLayerOrderGet() {
			// Extended: the layers from front to back, as they are drawn
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto tileMap = owner->GetLevelHandler()->TileMap();
			owner->MapScriptLayer(4);
			SmallVector<std::int32_t, 16> order;
			if (tileMap != nullptr) {
				for (std::int32_t index : tileMap->GetLayerOrder()) {
					order.push_back(index);
				}
			}
			asITypeInfo* arrayType = owner->GetEngine()->GetTypeInfoByDecl("array<jjLAYER@>");
			CScriptArray* arr = CScriptArray::Create(arrayType, (std::uint32_t)order.size());
			for (std::size_t i = 0; i < order.size(); i++) {
				jjLAYER* proxy = owner->GetLayerProxy(order[i]);	// AddRef'd for us
				if (proxy != nullptr) {
					arr->SetValue((std::uint32_t)i, &proxy);	// AddRefs the handle into the array
					proxy->Release();							// drop our extra reference
				}
			}
			return arr;
		}
		bool jjLAYER::jjLayerOrderSet(const CScriptArray& order) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto tileMap = owner->GetLevelHandler()->TileMap();
			std::int32_t sprite = owner->MapScriptLayer(4);
			SmallVector<std::int32_t, 16> indices;
			bool hasSprite = false;
			for (std::uint32_t i = 0; i < order.GetSize(); i++) {
				jjLAYER* layer = *(jjLAYER* const*)order.At(i);
				if (layer == nullptr || layer->_layerIndex < 0) {
					return false;
				}
				hasSprite |= (layer->_layerIndex == sprite);
				indices.push_back(layer->_layerIndex);
			}
			if (tileMap == nullptr || !hasSprite) {
				return false;
			}
			tileMap->SetLayerOrder({ indices.data(), indices.size() });
			return true;
		}
		CScriptArray* jjLAYER::jjLayersFromLevel(const String& filename, const CScriptArray& layerIDs, std::int32_t tileIDAdjustmentFactor) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto* tileMap = owner->GetLevelHandler()->TileMap();
			asITypeInfo* arrayType = owner->GetEngine()->GetTypeInfoByDecl("array<jjLAYER@>");
			Compatibility::JJ2Level level;
			String path = (IsScriptFileNameSafe(filename) && StringUtils::lowercase(filename).hasSuffix(".j2l"_s) ? FindOriginalFile(filename) : String{});
			if (tileMap == nullptr || path.empty() || !level.Open(path, false)) {
				return CScriptArray::Create(arrayType);
			}
			CScriptArray* arr = CScriptArray::Create(arrayType, layerIDs.GetSize());
			for (std::uint32_t i = 0; i < layerIDs.GetSize(); i++) {
				Compatibility::JJ2OriginalData::Layer info;
				SmallVector<std::uint16_t, 0> tiles;
				std::uint32_t id = *(const std::uint32_t*)layerIDs.At(i);
				if (!level.GetScriptLayer((std::int32_t)((id - 1) & 7), tileMap->GetAnimatedTileCount(), info, tiles)) {
					info = {};
					info.Width = info.Height = 1;
					tiles.assign(1, 0);
				}
				jjLAYER* layer = owner->CreateLayer(info.Width, info.Height);
				layer->xSpeed = info.SpeedX;
				layer->ySpeed = info.SpeedY;
				layer->xAutoSpeed = info.AutoSpeedX;
				layer->yAutoSpeed = info.AutoSpeedY;
				layer->xOffset = info.OffsetX;
				layer->yOffset = info.OffsetY;
				layer->tileWidth = (info.Flags & 0x01) != 0;
				layer->tileHeight = (info.Flags & 0x02) != 0;
				layer->limitVisibleRegion = (info.Flags & 0x04) != 0;
				layer->textureSurface = ((info.Flags & 0x08) != 0 ? 1 : 0);
				layer->textureParams.option = (info.Flags & 0x10) != 0;
				layer->rotationAngle = info.RotationAngle;
				layer->rotationRadiusMultiplier = info.RotationRadius;
				layer->hasTileMap = layer->hasTiles = info.Used;
				layer->widthReal = RealLayerWidth(info.Width, layer->tileWidth && info.Used);
				layer->widthRounded = (layer->widthReal + 3) / 4;
				for (std::size_t j = 0; j < tiles.size(); j++) {
					std::uint16_t tile = tiles[j];
					if (tile != 0 && (tile & 0x8000) == 0) {
						tile = (std::uint16_t)(tile + tileIDAdjustmentFactor);
					}
					tileMap->SetTile(layer->_layerIndex, (std::int32_t)j % info.Width, (std::int32_t)j / info.Width, tile);
				}
				owner->PushLayerProperties(layer, true);
				arr->SetValue(i, &layer);
				layer->Release();
			}
			return arr;
		}
		bool jjLAYER::jjTilesFromTileset(const String& filename, std::uint32_t firstTileID, std::uint32_t tileCount, const CScriptArray* paletteColorMapping) {
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto* tileMap = owner->GetLevelHandler()->TileMap();
			String path = StringUtils::lowercase(filename);
			if (tileMap == nullptr || !path.hasSuffix(".j2t"_s)) {
				return false;
			}
			path = path.exceptSuffix(4);
			// The conversion adds the tile sets of an MLLE level already, its script asks for the same ones again
			if (tileMap->IsExtraTileSet(owner->GetAddedTileSets(), path, (std::int32_t)firstTileID, (std::int32_t)tileCount)) {
				owner->CountAddedTiles(tileCount);
				return true;
			}
			std::uint8_t mapping[256];
			bool mapped = (paletteColorMapping != nullptr && paletteColorMapping->GetSize() >= 256);
			for (std::uint32_t i = 0; mapped && i < 256; i++) {
				mapping[i] = *(const std::uint8_t*)paletteColorMapping->At(i);
			}
			std::int32_t count = (std::int32_t)std::min(tileCount, 4096u);
			if (firstTileID >= 4096 || !tileMap->AddTileSetAtRuntime(path, (std::int32_t)firstTileID, count, mapped ? mapping : nullptr)) {
				return false;
			}
			owner->CountAddedTiles((std::uint32_t)count);
			return true;
		}

		std::uint16_t jjLAYER::tileGet(int xTile, int yTile) {
			// Reads the packed tile value from the bound engine layer (same packed format as jjTileGet / TileMap::GetTile)
			if (_layerIndex < 0) {
				return 0;	// standalone layer: no engine-backed tile data
			}
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto tileMap = owner->GetLevelHandler()->TileMap();
			// Extended: a layer repeated sideways is there more than once
			if (xTile >= width && xTile < widthReal && width > 0) {
				xTile %= width;
			}
			return (tileMap != nullptr ? tileMap->GetTile(_layerIndex, xTile, yTile) : 0);
		}
		std::uint16_t jjLAYER::tileSet(int xTile, int yTile, std::uint16_t newTile) {
			if (_layerIndex < 0) {
				return 0;
			}
			auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			auto tileMap = owner->GetLevelHandler()->TileMap();
			if (tileMap != nullptr) {
				if (xTile >= width && xTile < widthReal && width > 0) {
					xTile %= width;
				}
				tileMap->SetTile(_layerIndex, xTile, yTile, newTile);
			}
			return newTile;
		}
		void jjLAYER::generateSettableTileArea(int xTile, int yTile, int width, int height) {
			// In this engine every tile is already directly settable via tileSet, so there's no separate settable area to carve out
		}
		void jjLAYER::generateSettableTileAreaAll() {
			// No-op for the same reason as generateSettableTileArea
		}

		bool jjPLAYERDRAW::get_shield(std::int32_t shield) const {
			return (shield >= 0 && shield < 32 && (Shields & (1u << shield)) != 0);
		}
		bool jjPLAYERDRAW::set_shield(std::int32_t shield, bool enable) {
			if (shield >= 0 && shield < 32) {
				Shields = (enable ? (Shields | (1u << shield)) : (Shields & ~(1u << shield)));
			}
			return enable;
		}
		jjPLAYER* jjPLAYERDRAW::get_player() const {
			return Owner;
		}
	}

	jjOBJ* get_jjObjects(std::int32_t index)
	{
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto* actor = owner->GetScriptObject(index);

		// Script-controlled objects return their persistent, writable jjOBJ (so edits affect the live object)
		if (auto* wrapper = runtime_cast<Legacy::ScriptLegacyObject>(actor)) {
			jjOBJ* obj = wrapper->GetObject();
			obj->AddRef();
			return obj;
		}

		// Extended: so do natively-spawned ones
		if (jjOBJ* native = owner->GetNativeObject(index)) {
			native->AddRef();
			return native;
		}

		// As JJ2+ (st177): a deleted object reads as it was left until its number is reused
		if (jjOBJ* left = owner->GetSlotObject(index)) {
			left->AddRef();
			return left;
		}

		// An unknown ID: an inactive object
		void* mem = asAllocMem(sizeof(jjOBJ));
		auto* obj = new(mem) jjOBJ();
		obj->objectID = (std::int16_t)index;
		return obj;
	}

	jjOBJ* get_jjObjectPresets(std::int8_t id)
	{
		// Extended: the presets persist, so a behavior given to one is what objects of that event run (see
		// LevelScriptLoader::SpawnPresetOverride)
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		jjOBJ* preset = owner->GetPreset((std::uint8_t)id);
		preset->AddRef();
		return preset;
	}

	void jjAddParticleTileExplosion(std::uint16_t xTile, std::uint16_t yTile, std::uint16_t tile, bool collapseSceneryStyle) {
		ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetParticles().AddTileExplosion(xTile, yTile, tile, collapseSceneryStyle);
	}
	void jjAddParticlePixelExplosion(float xPixel, float yPixel, int curFrame, int direction, int mode) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		if (jjANIMFRAME* frame = owner->GetAnimTable().GetFrame((std::uint32_t)curFrame)) {
			owner->GetParticles().AddPixelExplosion(xPixel, yPixel, *frame, direction, mode);
		}
	}

	jjPARTICLE* GetParticle(std::int32_t index) {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetParticles().Get(index);
	}

	jjPARTICLE* AddParticle(std::int32_t particleType) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		std::uint32_t rain = 0;
		if (particleType == 8) {
			// The drops of rain are an animation of ANIM::COMMON
			auto& anims = owner->GetAnimTable();
			std::uint32_t anim = anims.GetFirstAnim(22) + 2;
			rain = anims.GetCurFrame(anim, 0);
		}
		return owner->GetParticles().Add((std::uint8_t)particleType, rain);
	}

	std::int32_t get_jjPlayerCount() {
		// (local: as real JJ2+ in SP, st180; online the remote players will count too, the server stage)
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return owner->GetPlayers().size();
	}
	std::int32_t get_jjLocalPlayerCount() {
		// Extended: every player of a local game is local (online, the remote players would count too: not done yet)
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return owner->GetPlayers().size();
	}

	jjPLAYER* get_jjP() {

		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return owner->GetPlayerBackingStore(0);
	}
	jjPLAYER* get_jjPlayers(std::uint8_t index) {

		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return owner->GetPlayerBackingStore(index);
	}
	jjPLAYER* get_jjLocalPlayers(std::uint8_t index) {

		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return owner->GetPlayerBackingStore(index);
	}

	jjSTREAM* mlleWeaponData() {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		jjSTREAM* stream = jjSTREAM::Create();
		stream->SetData(_this->GetMlleWeapons());
		return stream;
	}

	void mlleReapplyPalette() {
		// MLLE::Palette is the level's palette, captured at load (jjBackupPalette)
		ScriptLoader::FromActiveContext<LevelScriptLoader>()->ReapplyLevelPalette();
	}

	void mlleSpawnOffgrids() {
		// The level's off-grid objects are spawned by the event map already
	}

	void mlleSpawnOffgridsLocal() {
		// The level's off-grid objects are spawned by the event map already
	}

	float get_sinTable(std::uint32_t angle) {
		// Extended: JJ2's table holds 16.16 fixed point
		return (float)((std::int32_t)(std::sin((angle & 1023) * 6.283185307179586 / 1024.0) * 65536.0) / 65536.0);
	};
	float get_cosTable(std::uint32_t angle) {
		return (float)((std::int32_t)(std::cos((angle & 1023) * 6.283185307179586 / 1024.0) * 65536.0) / 65536.0);
	};
	std::uint32_t RandWord32() {
		return Random().Next();
	}
	std::uint64_t unixTimeSec() {
		return Containers::DateTime::UtcNow().ToUnixMilliseconds() / 1000;
	}
	std::uint64_t unixTimeMs() {
		return Containers::DateTime::UtcNow().ToUnixMilliseconds();
	}

	bool jjRegexIsValid(const String& expression) {

		try {
			std::regex r(expression.begin(), expression.end());
			return true;
		} catch (std::regex_error& e) {
			return false;
		}
	}
	// Extended: the whole match and its groups (an unmatched group is empty); nothing when there is no match
	static void StoreRegexResults(const std::match_results<const char*>& m, CScriptArray& results) {
		results.Resize((std::uint32_t)m.size());
		for (std::uint32_t i = 0; i < (std::uint32_t)m.size(); i++) {
			std::string group = m[i].str();
			String value(group.data(), group.size());
			results.SetValue(i, &value);
		}
	}

	bool jjRegexMatch(const String& text, const String& expression, bool ignoreCase) {
		
		try {
			auto flags = std::regex_constants::ECMAScript;
			if (ignoreCase) {
				flags |= std::regex_constants::icase;
			}
			std::regex r(expression.begin(), expression.end(), flags);
			return std::regex_match(text.begin(), text.end(), r);
		} catch (std::regex_error& e) {
			LOGE("Failed to process regular expression: {}", e.what());
			return false;
		}
	}
	bool jjRegexMatchWithResults(const String& text, const String& expression, CScriptArray& results, bool ignoreCase) {

		try {
			auto flags = std::regex_constants::ECMAScript;
			if (ignoreCase) {
				flags |= std::regex_constants::icase;
			}
			std::match_results<const char*> m;
			std::regex r(expression.begin(), expression.end(), flags);
			bool success = std::regex_match(text.begin(), text.end(), m, r);
			StoreRegexResults(m, results);
			return success;
		} catch (std::regex_error& e) {
			LOGE("Failed to process regular expression: {}", e.what());
			return false;
		}
	}
	bool jjRegexSearch(const String& text, const String& expression, bool ignoreCase) {

		try {
			auto flags = std::regex_constants::ECMAScript;
			if (ignoreCase) {
				flags |= std::regex_constants::icase;
			}
			std::regex r(expression.begin(), expression.end(), flags);
			return std::regex_search(text.begin(), text.end(), r);
		} catch (std::regex_error& e) {
			LOGE("Failed to process regular expression: {}", e.what());
			return false;
		}
	}
	bool jjRegexSearchWithResults(const String& text, const String& expression, CScriptArray& results, bool ignoreCase) {

		try {
			auto flags = std::regex_constants::ECMAScript;
			if (ignoreCase) {
				flags |= std::regex_constants::icase;
			}
			std::match_results<const char*> m;
			std::regex r(expression.begin(), expression.end(), flags);
			bool success = std::regex_search(text.begin(), text.end(), m, r);
			StoreRegexResults(m, results);
			return success;
		} catch (std::regex_error& e) {
			LOGE("Failed to process regular expression: {}", e.what());
			return false;
		}
	}
	String jjRegexReplace(const String& text, const String& expression, const String& replacement, bool ignoreCase) {

		try {
			auto flags = std::regex_constants::ECMAScript;
			if (ignoreCase) {
				flags |= std::regex_constants::icase;
			}
			std::regex r(expression.begin(), expression.end(), flags);
			std::string textStr = text;
			std::string replacementStr = replacement;
			return std::regex_replace(textStr, r, replacementStr);
		} catch (std::regex_error& e) {
			LOGE("Failed to process regular expression: {}", e.what());
			return text;
		}
	}

	std::int32_t GetFPS() {
		return (std::int32_t)theApplication().GetFrameTimer().GetAverageFps();
	}

	// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
	bool isAdmin() {
		noop(); return false;
	}

	std::int32_t LevelScriptLoader::GetDifficulty() {

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		switch (_this->_levelHandler->_difficulty) {
			case GameDifficulty::Easy: return 0;
			default:
			case GameDifficulty::Normal: return 1;
			case GameDifficulty::Hard: return 2;
		}
	}
	std::int32_t LevelScriptLoader::SetDifficulty(std::int32_t value) {

		if (value >= 0 && value <= 2) {
			auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
			_this->_levelHandler->_difficulty = (GameDifficulty)value;
		}
		return value;
	}

	// Extended: a file's bare name in lower case, `extension` in place of its own when given
	static String BareFileName(StringView path, StringView extension) {
		auto slash = path.findLastAny("/\\"_s);
		if (slash != nullptr) {
			path = path.suffix(slash.end());
		}
		if (!extension.empty()) {
			auto dot = path.findLast('.');
			if (dot != nullptr) {
				path = path.prefix(dot.begin());
			}
		}
		return StringUtils::lowercase(String(path + extension));
	}

	String getLevelFileName() {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return BareFileName(owner->GetLevelHandler()->GetLevelName(), ".j2l"_s);
	}
	String getCurrLevelName() {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return owner->GetLevelHandler()->GetLevelDisplayName();
	}
	void setCurrLevelName(const String& in) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		owner->GetLevelHandler()->SetLevelDisplayName(in);
	}
	String LevelScriptLoader::get_jjMusicFileName() {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->ScriptMusicFileName();
	}
	String LevelScriptLoader::ScriptMusicFileName() {
		// The level's own music until a script loads one (lower case, as JJ2+ 6.6d)
		if (!_musicFileNameSet) {
			_musicFileName = StringUtils::lowercase(BareFileName(_levelHandler->_musicCurrentPath, {}));
			_musicFileNameSet = true;
		}
		return _musicFileName;
	}
	String get_jjTilesetFileName() {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto tileMap = owner->GetLevelHandler()->TileMap();
		if (tileMap == nullptr) {
			return "";
		}
		auto paths = tileMap->GetUsedTileSetPaths();
		return (paths.empty() ? String{} : BareFileName(paths[0], ".j2t"_s));
	}

	String LevelScriptLoader::get_jjHelpStrings(std::uint32_t index) {

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->GetLevelText(index);
	}
	void LevelScriptLoader::set_jjHelpStrings(std::uint32_t index, const String& text) {

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->OverrideLevelText(index, text);
	}

	// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
	std::int32_t get_gameState() {
		noop(); return 0;
	}

	// TODO

	void LevelScriptLoader::jjAlert(const String& text, bool sendToAll, std::uint32_t size)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->ShowLevelText(text);
	}
	void LevelScriptLoader::jjPrint(const String& text, bool timestamp) {
		LOGW("{}", text);
	}
	void LevelScriptLoader::jjDebug(const String& text, bool timestamp) {
		LOGD("{}", text);
	}
	void LevelScriptLoader::jjChat(const String& text, bool teamchat) {
		// (the local part; sending it to the server and team chat are the server stage's)
		LOGW("{}", text);

		if (text.hasPrefix('/')) {
			// TODO: Process command
			return;
		}

		// TODO: teamchat
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->_console->WriteLine(UI::MessageLevel::Info, text);
	}
	void LevelScriptLoader::jjConsole(const String& text, bool sendToAll) {
		// (the local part; sendToAll is the server stage's)
		LOGW("{}", text);

		// TODO: sendToAll
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->_console->WriteLine(UI::MessageLevel::Important, text);
	}
	void LevelScriptLoader::jjSpy(const String& text) {
		LOGD("{}", text);
	}

	// TODO

	// Extended: Resurrection scales the view to the window, so there are no black borders (real JJ2+'s 0 too when
	// the window isn't larger than the level allows, st180)
	std::int32_t getBorderWidth() {
		return 0;
	}
	std::int32_t getBorderHeight() {
		return 0;
	}
	// Extended: kept for the script to read back; Resurrection lays out its split screen by its own preference
	static bool verticalSplitscreen = false;
	bool getSplitscreenType() {
		return verticalSplitscreen;
	}
	bool setSplitscreenType(bool value) {
		verticalSplitscreen = value;
		return value;
	}

	// TODO

	// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
	std::int32_t get_teamScore(std::int32_t color) {
		noop(); return 0;
	}
	std::int32_t GetMaxHealth() {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto players = owner->GetPlayers();
		return (players.size() == 0 ? 5 : players[0]->GetMaxHealth());
	}
	std::int32_t GetStartHealth() {
		// Players spawn at full health, so the starting health matches the maximum health
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto players = owner->GetPlayers();
		return (players.size() == 0 ? 5 : players[0]->GetMaxHealth());
	}

	// TODO

	// Extended: jjLayer*[] take JJ2's layer numbers (1-8) and are the properties of jjLayers[]
#define JJ_LAYER_PROPERTY(type, name, proxyMember)															\
	type LevelScriptLoader::get_layer##name(std::uint8_t id) {												\
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();									\
		Legacy::jjLAYER* layer = _this->FindLayer(id);														\
		return (layer != nullptr ? (type)layer->proxyMember : (type)0);										\
	}																										\
	type LevelScriptLoader::set_layer##name(std::uint8_t id, type value) {									\
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();									\
		Legacy::jjLAYER* layer = _this->FindLayer(id);														\
		if (layer != nullptr) {																				\
			layer->proxyMember = value;																		\
			_this->PushLayerProperties(layer, false);														\
		}																									\
		return value;																						\
	}

	JJ_LAYER_PROPERTY(float, XOffset, xOffset)
	JJ_LAYER_PROPERTY(float, YOffset, yOffset)
	JJ_LAYER_PROPERTY(float, XSpeed, xSpeed)
	JJ_LAYER_PROPERTY(float, YSpeed, ySpeed)
	JJ_LAYER_PROPERTY(float, XAutoSpeed, xAutoSpeed)
	JJ_LAYER_PROPERTY(float, YAutoSpeed, yAutoSpeed)
	JJ_LAYER_PROPERTY(bool, HasTiles, hasTiles)
	JJ_LAYER_PROPERTY(bool, TileHeight, tileHeight)
	JJ_LAYER_PROPERTY(bool, TileWidth, tileWidth)
	JJ_LAYER_PROPERTY(bool, LimitVisibleRegion, limitVisibleRegion)
#undef JJ_LAYER_PROPERTY

	std::int32_t LevelScriptLoader::get_layerWidth(std::uint8_t id) {
		auto* layer = ScriptLoader::FromActiveContext<LevelScriptLoader>()->FindLayer(id);
		return (layer != nullptr ? layer->width : 0);
	}
	std::int32_t LevelScriptLoader::get_layerRealWidth(std::uint8_t id) {
		auto* layer = ScriptLoader::FromActiveContext<LevelScriptLoader>()->FindLayer(id);
		return (layer != nullptr ? layer->widthReal : 0);
	}
	std::int32_t LevelScriptLoader::get_layerRoundedWidth(std::uint8_t id) {
		return (get_layerRealWidth(id) + 3) / 4;
	}
	std::int32_t LevelScriptLoader::get_layerHeight(std::uint8_t id) {
		auto* layer = ScriptLoader::FromActiveContext<LevelScriptLoader>()->FindLayer(id);
		return (layer != nullptr ? layer->height : 0);
	}

	void LevelScriptLoader::setLayerXSpeedSeamlessly(std::uint8_t id, float newspeed, bool newSpeedIsAnAutoSpeed) {
		// TODO: JJ2+ also keeps the layer where it was before its speed changed
		if (newSpeedIsAnAutoSpeed) {
			set_layerXAutoSpeed(id, newspeed);
		} else {
			set_layerXSpeed(id, newspeed);
		}
	}
	void LevelScriptLoader::setLayerYSpeedSeamlessly(std::uint8_t id, float newspeed, bool newSpeedIsAnAutoSpeed) {
		if (newSpeedIsAnAutoSpeed) {
			set_layerYAutoSpeed(id, newspeed);
		} else {
			set_layerYSpeed(id, newspeed);
		}
	}


	// TODO

	void LevelScriptLoader::jjDrawPixel(float xPixel, float yPixel, std::uint8_t color, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		// Extended: a rectangle of one pixel (as the Rust port draws it)
		jjDrawRectangle(xPixel, yPixel, 1, 1, color, mode, param, layerZ, layerXY, playerID);
	}

	void LevelScriptLoader::jjDrawRectangle(float xPixel, float yPixel, std::int32_t width, std::int32_t height, std::uint8_t color, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		// Extended: a flat rectangle in the world, drawn from the palette texture's colour (a 1x1 texel stretched)
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto* tileMap = _this->_levelHandler->TileMap();
		Texture* palette = ContentResolver::Get().GetPaletteTexture();
		if (tileMap == nullptr || palette == nullptr || width <= 0 || height <= 0 || ContentResolver::Get().IsHeadless()) {
			return;
		}
		Vector2i texSize = palette->GetSize();
		Tiles::TileMap::DestructibleDebris d = {};
		d.Pos = Vector2f(xPixel + width * 0.5f, yPixel + height * 0.5f);
		d.Depth = tileMap->GetScriptDrawDepth(layerZ);
		d.Size = Vector2f((float)width, (float)height);
		d.Scale = 1.0f;
		d.Alpha = Legacy::SpriteModeToAlpha(mode, param);
		d.Time = 1.0f;
		d.TexScaleX = 0.0f;
		d.TexBiasX = (color + 0.5f) / texSize.X;
		d.TexScaleY = 0.0f;
		d.TexBiasY = 0.5f / texSize.Y;
		d.DiffuseTexture = palette;
		d.PaletteOffset = -1;
		d.Flags = Tiles::TileMap::DebrisFlags::None;
		tileMap->AddScriptSprite(d);
	}

	void LevelScriptLoader::SpawnMorphExplosions() {
		// Extended: at the start of each tick after the objects ran: one EXPLOSION a tick for 34 ticks near the player,
		// in AMMO animations 71, 82, 6, 7 and round (JJ2+ 6.6d, st172/st173; where exactly is JJ2's randomness, here
		// the same small hash as the Rust port's)
		static constexpr std::uint32_t Anims[4] = { 71, 82, 6, 7 };
		for (auto* player : _levelHandler->_players) {
			std::int32_t id = player->GetPlayerIndex();
			jjPLAYER* p = GetPlayerBackingStore(player);
			if (p == nullptr || p->MorphLeft <= 0) {
				continue;
			}
			p->MorphLeft--;
			std::int32_t k = 36 - p->MorphLeft;
			if (k < 1 || k > 34) {
				continue;
			}
			std::uint32_t h = ((std::uint32_t)_gameTicks * 1103515245u + 12345u + (std::uint32_t)id * 7919u) >> 8;
			float dx = (float)(h % 31) - 15.0f, dy = (float)((h >> 5) % 31) - 15.0f;
			Vector2f pos = player->GetPos();
			std::int32_t oid = AddScriptControlledObject(23, pos.X + dx, pos.Y + dy, nullptr);
			if (Legacy::jjOBJ* obj = GetObjectByID(oid)) {
				if (Legacy::jjOBJ* preset = _presets[23]) {
					obj->CopyPresetFrom(preset);
				}
				obj->behavior = 4205904;	// BEHAVIOR::EXPLOSION
				obj->curAnim = (std::uint16_t)(GetAnimTable().GetFirstAnim(0) + Anims[(k - 1) % 4]);
			}
		}
	}

	void LevelScriptLoader::DrawScriptPlayers() {
		// As jjDrawRotatedSpriteFromCurFrame() at the player, on layer 4 (JJ2+'s jjPLAYERDRAW::layer is always 4 here)
		for (auto* player : _levelHandler->_players) {
			const auto& s = player->_scriptDraw;
			if (!player->_hasScriptDraw || !s.Sprite || !s.Custom || player->_scriptInvisible) {
				continue;
			}
			Vector2f pos = player->_pos;
			DrawWorldSprite(GetAnimTable().GetGraphics(s.CurFrame), pos.X + s.Offset.X, pos.Y + s.Offset.Y, 0, s.Scale.X, s.Scale.Y,
				4, s.SpriteMode, s.SpriteParam, s.Angle);
		}
	}

	void LevelScriptLoader::jjDrawSprite(float xPixel, float yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, std::int8_t direction, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->DrawWorldSprite(_this->ResolveSpriteGraphic(setID, animation, frame), xPixel, yPixel, direction, 1.0f, 1.0f, layerZ, mode, param);
	}

	void LevelScriptLoader::jjDrawSpriteFromCurFrame(float xPixel, float yPixel, std::uint32_t sprite, std::int8_t direction, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		std::int32_t frame = 0;
		auto* base = ResolveCurFrame(_this, sprite, frame);
		_this->DrawWorldSprite(base, xPixel, yPixel, direction, 1.0f, 1.0f, layerZ, mode, param);
	}

	void LevelScriptLoader::jjDrawResizedSprite(float xPixel, float yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, float xScale, float yScale, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->DrawWorldSprite(_this->ResolveSpriteGraphic(setID, animation, frame), xPixel, yPixel, 0, xScale, yScale, layerZ, mode, param);
	}

	void LevelScriptLoader::jjDrawResizedSpriteFromCurFrame(float xPixel, float yPixel, std::uint32_t sprite, float xScale, float yScale, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->DrawWorldSprite(_this->GetAnimTable().GetGraphics(sprite), xPixel, yPixel, 0, xScale, yScale, layerZ, mode, param);
	}

	void LevelScriptLoader::jjDrawRotatedSprite(float xPixel, float yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, std::int32_t angle, float xScale, float yScale, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->DrawWorldSprite(_this->ResolveSpriteGraphic(setID, animation, frame), xPixel, yPixel, 0, xScale, yScale, layerZ, mode, param, angle);
	}

	void LevelScriptLoader::jjDrawRotatedSpriteFromCurFrame(float xPixel, float yPixel, std::uint32_t sprite, std::int32_t angle, float xScale, float yScale, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		std::int32_t frame = 0;
		auto* base = ResolveCurFrame(_this, sprite, frame);
		_this->DrawWorldSprite(base, xPixel, yPixel, 0, xScale, yScale, layerZ, mode, param, angle);
	}

	void LevelScriptLoader::jjDrawSwingingVineSpriteFromCurFrame(float xPixel, float yPixel, std::uint32_t sprite, std::int32_t length, std::int32_t curvature, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		ScriptLoader::FromActiveContext<LevelScriptLoader>()->DrawScriptVine(nullptr, xPixel, yPixel, sprite, length, curvature, (std::uint32_t)mode, param, layerZ);
	}

	void LevelScriptLoader::DrawScriptVine(Legacy::jjCANVAS* canvas, float xPixel, float yPixel, std::uint32_t sprite, std::int32_t length, std::int32_t curvature,
		std::uint32_t mode, std::uint8_t param, std::int8_t layerZ)
	{
		// Extended: as the Rust port draws it - the frame's rows, repeated down `length` pixels, each moved sideways by a bend
		// that grows with the square of how far down it is (as measured in JJ2+)
		auto* base = GetAnimTable().GetGraphics(sprite);
		if (base == nullptr || base->TextureDiffuse == nullptr || base->FrameCount <= 0 || ContentResolver::Get().IsHeadless()) {
			return;
		}
		auto* tileMap = _levelHandler->TileMap();
		if (canvas == nullptr && tileMap == nullptr) {
			return;
		}
		const Recti rect = base->GetFrameRect(0);
		if (rect.W <= 0 || rect.H <= 0) {
			return;
		}
		const Vector2i anchor = base->GetFrameAnchor(0, false, false);
		const Vector2i texSize = base->TextureDiffuse->GetSize();
		bool indexed = (base->Flags & GenericGraphicResourceFlags::Indexed) == GenericGraphicResourceFlags::Indexed;
		std::int32_t paletteOffset = GetSpritePaletteOffset(indexed, mode, param);
		float alpha = Legacy::SpriteModeToAlpha(mode, param);
		std::int32_t rows = std::clamp(length, 0, 4096);
		for (std::int32_t v = 0; v < rows; v++) {
			std::int32_t bend = (std::int32_t)((std::int64_t)(curvature >> 6) * v * v / 65536);
			float left = xPixel - (float)anchor.X + (float)bend;
			float top = yPixel + (float)v;
			std::int32_t row = rect.Y + v % rect.H;
			Vector4f texCoords((float)rect.W / texSize.X, (float)rect.X / texSize.X, 1.0f / texSize.Y, (float)row / texSize.Y);
			if (canvas != nullptr) {
				canvas->Hud->DrawTexture(*base->TextureDiffuse.get(), Vector2f(left, top), UI::HUD::MainLayer, Vector2f((float)rect.W, 1.0f),
					texCoords, Colorf(1.0f, 1.0f, 1.0f, alpha), mode == Legacy::spriteType_BLENDLIGHTEN, 0.0f, paletteOffset);
			} else {
				Tiles::TileMap::DestructibleDebris d = {};
				d.Pos = Vector2f(left + rect.W * 0.5f, top + 0.5f);
				d.Depth = tileMap->GetScriptDrawDepth(layerZ);
				d.Size = Vector2f((float)rect.W, 1.0f);
				d.Scale = 1.0f;
				d.Alpha = alpha;
				d.Time = 1.0f;
				d.TexScaleX = texCoords.X;
				d.TexBiasX = texCoords.Y;
				d.TexScaleY = texCoords.Z;
				d.TexBiasY = texCoords.W;
				d.DiffuseTexture = base->TextureDiffuse.get();
				d.PaletteOffset = paletteOffset;
				d.Flags = Tiles::TileMap::DebrisFlags::None;
				tileMap->AddScriptSprite(d);
			}
		}
	}

	void LevelScriptLoader::jjDrawTile(float xPixel, float yPixel, std::uint16_t tile, std::uint32_t tileQuadrant, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		// Extended: a tile or one of its quarters in the level (see ResolveJJ2TileGraphic())
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto* tileMap = _this->_levelHandler->TileMap();
		Texture* texture; Vector4f texCoords; Vector2f size; bool indexed;
		if (tileMap == nullptr || ContentResolver::Get().IsHeadless() || !_this->ResolveJJ2TileGraphic(tile, tileQuadrant, texture, texCoords, size, indexed)) {
			return;
		}
		Tiles::TileMap::DestructibleDebris d = {};
		d.Pos = Vector2f(xPixel + size.X * 0.5f, yPixel + size.Y * 0.5f);
		d.Depth = tileMap->GetScriptDrawDepth(layerZ);
		d.Size = size;
		d.Scale = 1.0f;
		d.Alpha = 1.0f;
		d.Time = 1.0f;
		d.TexScaleX = texCoords.X;
		d.TexBiasX = texCoords.Y;
		d.TexScaleY = texCoords.Z;
		d.TexBiasY = texCoords.W;
		d.DiffuseTexture = texture;
		d.PaletteOffset = (indexed ? 0 : -1);
		d.Flags = Tiles::TileMap::DebrisFlags::None;
		tileMap->AddScriptSprite(d);
	}

	bool LevelScriptLoader::ResolveJJ2TileGraphic(std::uint16_t value, std::uint32_t quadrant, Texture*& texture, Vector4f& texCoords, Vector2f& size, bool& indexed)
	{
		// A quarter of a flipped tile is that quarter of the flipped picture, as the Rust port draws it
		constexpr std::int32_t TileSize = Tiles::TileSet::DefaultTileSize;
		auto* tileMap = _levelHandler->TileMap();
		if (tileMap == nullptr) {
			return false;
		}
		Tiles::LayerTile t = {};
		t.TileID = (std::uint16_t)((value & 0x8000) != 0 ? tileMap->_animatedTilesOffset + (value & 0x0FFF) : (value & 0x0FFF));
		std::int32_t tileId = tileMap->ResolveTileID(t);
		if (tileId == 0) {
			return false;
		}
		auto* tileSet = tileMap->ResolveTileSet(tileId);
		if (tileSet == nullptr) {
			return false;
		}
		texture = tileSet->ResolveTextureDiffuse(tileId);
		if (texture == nullptr) {
			return false;
		}
		indexed = tileSet->IsIndexed;
		bool flipX = (value & 0x1000) != 0, flipY = (value & 0x2000) != 0;
		float x0 = (float)((tileId % tileSet->TilesPerRow) * (TileSize + 2) + 1);
		float y0 = (float)((tileId / tileSet->TilesPerRow) * (TileSize + 2) + 1);
		float part = (float)TileSize;
		if (quadrant < 4) {
			part = (float)(TileSize / 2);
			x0 += (float)(((quadrant % 2) ^ (flipX ? 1 : 0)) * (TileSize / 2));
			y0 += (float)(((quadrant / 2) ^ (flipY ? 1 : 0)) * (TileSize / 2));
		}
		Vector2i texSize = texture->GetSize();
		texCoords = Vector4f(part / texSize.X, x0 / texSize.X, part / texSize.Y, y0 / texSize.Y);
		if (flipX) {
			texCoords.Y += texCoords.X;
			texCoords.X = -texCoords.X;
		}
		if (flipY) {
			texCoords.W += texCoords.Z;
			texCoords.Z = -texCoords.Z;
		}
		size = Vector2f(part, part);
		return true;
	}

	void LevelScriptLoader::jjDrawString(float xPixel, float yPixel, const String& text, std::uint32_t size, std::uint32_t mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->DrawScriptTextByMode(nullptr, xPixel, yPixel, text, _this->GetFontFirstFrame(size), mode, param, layerZ, layerXY, playerID);
	}

	void LevelScriptLoader::jjDrawStringEx(float xPixel, float yPixel, const String& text, std::uint32_t size, const jjTEXTAPPEARANCE& appearance, std::uint8_t param1, spriteType spriteMode, std::uint8_t param2, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->DrawScriptText(nullptr, xPixel, yPixel, text, _this->GetFontFirstFrame(size), appearance, param1, (std::uint32_t)spriteMode, param2, layerZ, layerXY, playerID);
	}

	void LevelScriptLoader::BlastPlayers(float x, float y, float maxDistance, Legacy::jjOBJ* src)
	{
#if defined(WITH_MULTIPLAYER)
		// 1.24's Obj_fn_42e0b0: a blast of a player's (positive maxDistance) hurts the other players less than 48 px away
		// (whole pixels, 0x900) where players hurt each other; only the server decides it (JJ2+ docs, jjOBJ::blast)
		if (src != nullptr && src->get_creatorType() == 32768u && maxDistance > 0.0f) {	// (CREATOR::PLAYER)
			auto* mpHandler = runtime_cast<Multiplayer::MpLevelHandler>(_levelHandler);
			auto players = GetPlayers();
			std::uint32_t creator = src->get_creatorID();
			if (mpHandler != nullptr && mpHandler->ArePlayersHarmful() && creator < players.size()) {
				auto* attacker = runtime_cast<Actors::Multiplayer::PlayerOnServer>(players[creator]);
				auto fx = [](float v) { return (std::int32_t)std::lround((double)v * 65536.0); };
				for (std::uint32_t i = 0; i < players.size() && attacker != nullptr; i++) {
					auto* target = runtime_cast<Actors::Multiplayer::PlayerOnServer>(players[i]);
					if (i == creator || target == nullptr) {
						continue;
					}
					std::int64_t dx = (fx(x) - fx(target->_pos.X)) / 65536, dy = (fx(y) - fx(target->_pos.Y)) / 65536;
					if (dx * dx + dy * dy < 0x900) {
						target->HitByBlast(attacker);
					}
				}
			}
		}
#endif
		// Measured in JJ2+ 6.6d (st39-st42): maxDistance is compared with the square of the distance, and the throw is half
		// the horizontal distance, up to 8, away from the object. (Real JJ2+ stopped
		// throwing a player after it had thrown them to the right once; that isn't copied.)
		for (auto* player : _levelHandler->_players) {
			float dx = x - player->_pos.X;
			float dy = y - player->_pos.Y;
			if (dx * dx + dy * dy <= maxDistance) {
				player->ApplyScriptBlast(-std::clamp(dx * 0.5f, -8.0f, 8.0f));
				_levelHandler->HandlePlayerPushed(player);
			}
		}
	}

	std::int32_t LevelScriptLoader::GetSpritePaletteOffset(bool indexed, std::uint32_t mode, std::uint8_t param)
	{
		if (!indexed) {
			return -1;
		}
		if ((mode != Legacy::spriteType_PALSHIFT && mode != Legacy::spriteType_TRANSLUCENTPALSHIFT) || param == 0 || ContentResolver::Get().IsHeadless()) {
			return 0;
		}
		// A shift with no row free draws as it is
		std::int32_t& offset = _shiftedPalettes[param];
		if (offset < 0) {
			offset = std::max(ContentResolver::Get().AcquireShiftedPaletteOffset(param), 0);
		}
		return offset;
	}

	std::uint32_t LevelScriptLoader::GetFontFirstFrame(std::uint32_t size)
	{
		// The fonts: medium, small and large (the set is loaded by the first use, as with any other)
		auto& table = GetAnimTable();
		auto* animation = table.GetAnim(table.GetFirstAnim(46) + size % 3);
		return (animation != nullptr ? animation->FirstFrame : 0);
	}

	void LevelScriptLoader::DrawScriptTextByMode(Legacy::jjCANVAS* canvas, float xPixel, float yPixel, StringView text, std::uint32_t font, std::uint32_t mode, std::uint8_t param,
		std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID)
	{
		Legacy::jjTEXTAPPEARANCE look;
		look = mode;
		// DARK is dimmed, BOUNCE and SPIN take the parameter as how far apart the letters move, PALSHIFT as the shift
		switch (mode) {
			case 1: DrawScriptText(canvas, xPixel, yPixel, text, font, look, 0, Legacy::spriteType_BRIGHTNESS, 80, layerZ, layerXY, playerID); break;
			case 3:
			case 4: DrawScriptText(canvas, xPixel, yPixel, text, font, look, param, Legacy::spriteType_PALSHIFT, 0, layerZ, layerXY, playerID); break;
			case 5: DrawScriptText(canvas, xPixel, yPixel, text, font, look, 0, Legacy::spriteType_PALSHIFT, param, layerZ, layerXY, playerID); break;
			default: DrawScriptText(canvas, xPixel, yPixel, text, font, look, 0, Legacy::spriteType_PALSHIFT, 0, layerZ, layerXY, playerID); break;
		}
	}

	void LevelScriptLoader::DrawScriptText(Legacy::jjCANVAS* canvas, float xPixel, float yPixel, StringView text, std::uint32_t font, const Legacy::jjTEXTAPPEARANCE& look,
		std::int32_t amp, std::uint32_t spriteMode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID)
	{
		if (font == 0) {
			return;
		}
		auto& table = GetAnimTable();
		// The height of a capital letter and a third more
		auto* capital = table.GetFrame(font + 33);
		std::int32_t h = (capital != nullptr ? (std::int32_t)capital->height : 12);
		SmallVector<Legacy::TextLine, 0> lines;
		Legacy::LayoutText(table, font, text, look, h + h / 3, lines);
		std::int32_t view = _levelHandler->GetViewSize().X;
		// The letters' frames hang from a line 10 pixels above the position, in every size
		float y = yPixel - 10.0f;
		for (const auto& line : lines) {
			float left = (canvas != nullptr ? (float)Legacy::AlignText(look.align, (std::int32_t)xPixel, line.Width, view)
				: xPixel + (float)Legacy::AlignText(std::max((std::int32_t)look.align, 1), 0, line.Width, view));
			for (const auto& l : line.Letters) {
				std::uint8_t p = (spriteMode == Legacy::spriteType_NORMAL || spriteMode == Legacy::spriteType_BRIGHTNESS ? param : (std::uint8_t)(param + l.Shift));
				// The letters that move go round, each a little behind the one before
				float turn = ((float)_gameTicks * 8.0f + (float)l.At * (32.0f + (float)amp)) * fTwoPi / 1024.0f * 2.0f;
				float dx = std::round(std::cos(turn) * (float)(look.xAmp * 4));
				float dy = std::round(std::sin(turn) * (float)(look.yAmp * 4));
				float x = left + (float)l.X + dx, ly = y + (float)l.Y + dy;
				if (canvas != nullptr) {
					canvas->DrawCurFrameSprite((std::int32_t)x, (std::int32_t)ly, font + l.Frame, 1, spriteMode, p);
				} else {
					jjDrawSpriteFromCurFrame(x, ly, font + l.Frame, 1, (Legacy::spriteType)spriteMode, p, layerZ, layerXY, playerID);
				}
			}
		}
	}

	std::int32_t LevelScriptLoader::jjGetStringWidth(const String& text, std::uint32_t size, const jjTEXTAPPEARANCE& style) {
		// The fonts: medium, small and large (the set is loaded by the first use, as with any other)
		auto& table = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetAnimTable();
		auto* animation = table.GetAnim(table.GetFirstAnim(46) + size % 3);
		return (animation != nullptr ? MeasureText(table, animation->FirstFrame, text, style) : 0);
	}

	void LevelScriptLoader::SetDarknessColor(std::uint8_t red, std::uint8_t green, std::uint8_t blue)
	{
		// The conversion keeps MLLE's darkness colour as the level's ambient colour; the lighting pass darkens to it
		Vector3f color(red / 255.0f, green / 255.0f, blue / 255.0f);
		auto& light = _levelHandler->_defaultAmbientLight;
		light.X = color.X; light.Y = color.Y; light.Z = color.Z;
		for (auto& viewport : _levelHandler->_assignedViewports) {
			viewport->_ambientLight.X = color.X; viewport->_ambientLight.Y = color.Y; viewport->_ambientLight.Z = color.Z;
		}
	}

	void jjSetDarknessColor(jjPALCOLOR color) {
		ScriptLoader::FromActiveContext<LevelScriptLoader>()->SetDarknessColor(color.red, color.green, color.blue);
	}
	// Extended: the textured background is JJ2 layer 8's renderer (Sky + style) and its colour (fade colour, stars in alpha)
	LevelScriptLoader::TexturedBGState& LevelScriptLoader::GetTexturedBG()
	{
		auto& bg = _texturedBG;
		if (!bg.Init) {
			bg.Init = true;
			auto* tileMap = _levelHandler->_tileMap.get();
			std::int32_t index = (tileMap != nullptr ? tileMap->MapJJ2Layer(8) : -1);
			if (index >= 0 && index < (std::int32_t)tileMap->_layers.size()) {
				const auto& desc = tileMap->_layers[index].Description;
				if (desc.RendererType >= Tiles::LayerRendererType::Sky) {
					bg.Used = true;
					bg.Style = (std::int32_t)desc.RendererType - (std::int32_t)Tiles::LayerRendererType::Sky;
					bg.Fade[0] = (std::uint8_t)std::round(desc.Color.X * 255.0f);
					bg.Fade[1] = (std::uint8_t)std::round(desc.Color.Y * 255.0f);
					bg.Fade[2] = (std::uint8_t)std::round(desc.Color.Z * 255.0f);
					bg.Stars = (desc.Color.W >= 0.5f);
				}
			}
		}
		return bg;
	}

	void LevelScriptLoader::ApplyTexturedBG()
	{
		auto& bg = GetTexturedBG();
		auto* tileMap = _levelHandler->_tileMap.get();
		std::int32_t index = (tileMap != nullptr ? tileMap->MapJJ2Layer(8) : -1);
		if (index < 0 || index >= (std::int32_t)tileMap->_layers.size()) {
			return;
		}
		auto& desc = tileMap->_layers[index].Description;
		if (bg.Used) {
			desc.RendererType = (Tiles::LayerRendererType)((std::int32_t)Tiles::LayerRendererType::Sky + (bg.Style == 1 ? 1 : 0));
			desc.Color = Vector4f(bg.Fade[0] / 255.0f, bg.Fade[1] / 255.0f, bg.Fade[2] / 255.0f, bg.Stars ? 1.0f : 0.0f);
			tileMap->_texturedBackgroundLayer = index;
		} else if (desc.RendererType >= Tiles::LayerRendererType::Sky) {
			desc.RendererType = Tiles::LayerRendererType::Default;
			desc.Color = Vector4f(1.0f, 1.0f, 1.0f, 1.0f);
		}
	}

	void LevelScriptLoader::GrantPickup(const Legacy::jjOBJ* obj, std::int32_t playerIndex, std::int32_t frequency)
	{
		// Only for the level's objects. Every call counts, and every 8th of a player gives a fast fire; the others
		// give a gem or a carrot with a chance of 1 in frequency (JJ2+ 6.6d: 40 calls gave 5 fast fires). JJ2's
		// random numbers aren't emulated.
		if (obj->_creatorType != 16384 /*CREATOR::LEVEL*/) {
			return;
		}
		std::uint32_t& granted = _grantedPickups[playerIndex & 3];
		granted++;
		std::uint8_t eventId;
		if (granted % 8 == 0) {
			eventId = 61;	// OBJECT::FASTFIRE
		} else {
			if (frequency <= 0 || Random().Next(0, (std::uint32_t)frequency) != 0) {
				return;
			}
			std::uint32_t kind = Random().Next(0, 4);
			eventId = (kind < 3 ? (std::uint8_t)(63 + kind) : 72);	// OBJECT::REDGEM, GREENGEM, BLUEGEM, CARROT
		}
		float x = obj->xPos + (obj->direction < 0 ? -16.0f : 16.0f);
		std::int32_t id = AddObjectFromEvent(eventId, x, obj->yPos);
		if (Legacy::jjOBJ* pickup = GetNativeObject(id)) {
			pickup->_creatorID = (std::uint16_t)obj->objectID;
			pickup->_creatorType = 0;	// CREATOR::OBJECT
		}
	}

	void LevelScriptLoader::SetFadeColorFromPalette(std::uint8_t index)
	{
		const auto& c = jjPalette.getConstColor(index);
		auto& bg = GetTexturedBG();
		bg.Fade[0] = c.red; bg.Fade[1] = c.green; bg.Fade[2] = c.blue;
		ApplyTexturedBG();
	}

	void jjSetFadeColors(std::uint8_t red, std::uint8_t green, std::uint8_t blue) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto& bg = _this->GetTexturedBG();
		bg.Fade[0] = red; bg.Fade[1] = green; bg.Fade[2] = blue;
		_this->ApplyTexturedBG();
	}
	void jjSetFadeColorsFromPalette(std::uint8_t paletteColorID) {
		ScriptLoader::FromActiveContext<LevelScriptLoader>()->SetFadeColorFromPalette(paletteColorID);
	}
	void jjSetFadeColorsFromPalcolor(jjPALCOLOR color) {
		jjSetFadeColors(color.red, color.green, color.blue);
	}
	jjPALCOLOR jjGetFadeColors() {
		auto& bg = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTexturedBG();
		jjPALCOLOR c;
		c.red = bg.Fade[0]; c.green = bg.Fade[1]; c.blue = bg.Fade[2];
		return c;
	}
	void jjUpdateTexturedBG() {
		// As JJ2+ 6.6d: the textured background takes layer 8's tiles again (JJ2+ makes its picture only then)
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		if (auto* tileMap = owner->GetLevelHandler()->TileMap()) {
			tileMap->RefreshTexturedBackground();
		}
	}
	// As JJ2+ 6.6d: the texture of jjLayers[8]
	std::int32_t get_jjTexturedBGTexture() {
		jjLAYER* layer = jjLAYER::get_jjLayers(8);
		std::int32_t texture = layer->GetTexture();
		layer->Release();
		return texture;
	}
	std::int32_t set_jjTexturedBGTexture(std::int32_t texture) {
		jjLAYER* layer = jjLAYER::get_jjLayers(8);
		layer->SetTexture(texture);
		texture = layer->GetTexture();
		layer->Release();
		return texture;
	}
	std::int32_t get_jjTexturedBGStyle() {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTexturedBG().Style;
	}
	std::int32_t set_jjTexturedBGStyle(std::int32_t style) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->GetTexturedBG().Style = style;
		_this->ApplyTexturedBG();
		return style;
	}
	bool get_jjTexturedBGUsed() {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTexturedBG().Used;
	}
	bool set_jjTexturedBGUsed(bool used) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->GetTexturedBG().Used = used;
		_this->ApplyTexturedBG();
		return used;
	}
	bool get_jjTexturedBGStars() {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTexturedBG().Stars;
	}
	bool set_jjTexturedBGStars(bool used) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->GetTexturedBG().Stars = used;
		_this->ApplyTexturedBG();
		return used;
	}
	float get_jjTexturedBGFadePositionX() {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTexturedBG().FadeX;
	}
	float set_jjTexturedBGFadePositionX(float value) {
		// TODO: the horizon is drawn where Resurrection puts it
		ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTexturedBG().FadeX = value;
		return value;
	}
	float get_jjTexturedBGFadePositionY() {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTexturedBG().FadeY;
	}
	float set_jjTexturedBGFadePositionY(float value) {
		ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetTexturedBG().FadeY = value;
		return value;
	}

	bool LevelScriptLoader::get_jjTriggers(std::uint8_t id) {
		//noop();

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->GetTrigger(id);
	}
	bool LevelScriptLoader::set_jjTriggers(std::uint8_t id, bool value) {
		//noop();

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->SetTrigger(id, value);
		return value;
	}
	// Extended: a script can't take screenshots here; JJ2+ answers false too when the request is dismissed
	bool LevelScriptLoader::jjTakeScreenshot(const String& filename) {
		return false;
	}

	bool LevelScriptLoader::jjSwitchTrigger(std::uint8_t id) {
		//noop();

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->SetTrigger(id, !_this->_levelHandler->GetTrigger(id));
		return _this->_levelHandler->GetTrigger(id);
	}

	bool LevelScriptLoader::isNumberedASFunctionEnabled(std::uint8_t id) {
		//noop();

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_enabledCallbacks[id];
	}
	bool LevelScriptLoader::setNumberedASFunctionEnabled(std::uint8_t id, bool value) {
		//noop();

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_enabledCallbacks.set(id, value);
		return value;
	}
	void LevelScriptLoader::reenableAllNumberedASFunctions() {
		//noop();

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_enabledCallbacks.setAll();
	}

	float LevelScriptLoader::getWaterLevel() {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->_waterLevel;
	}
	float LevelScriptLoader::getWaterLevel2() {
		// jjWaterTarget: where the water is moving to, or where it is
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto* h = _this->_levelHandler;
		return (h->_waterMoving ? h->_waterTarget : h->_waterLevel);
	}
	float LevelScriptLoader::setWaterLevel(float value, bool instant) {
		// Without instant the water moves there jjWaterChangeSpeed a frame (LevelHandler::OnBeginFrame())
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto* h = _this->_levelHandler;
		if (instant) {
			h->_waterLevel = value;
			h->_waterMoving = false;
		} else {
			h->_waterTarget = value;
			h->_waterMoving = (value != h->_waterLevel);
		}
		return value;
	}
	float LevelScriptLoader::get_waterChangeSpeed() {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->_waterChangeSpeed;
	}
	float LevelScriptLoader::set_waterChangeSpeed(float value) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return (_this->_levelHandler->_waterChangeSpeed = value);
	}
	std::int32_t LevelScriptLoader::get_waterLayer() {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->_waterLayer;
	}
	std::int32_t LevelScriptLoader::set_waterLayer(std::int32_t value) {
		// As JJ2+ 6.6d: a number that is no layer (MLLE writes 99 or 999) draws no water; for layers 1-8 the water is
		// still drawn in front of all of them (Resurrection's water is one pass over the whole scene)
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return (_this->_levelHandler->_waterLayer = value);
	}
	// As JJ2+ 6.6d: the water's colour, from the first one at its surface to the second at the bottom of the view (in
	// JJ2+ only in 16-bit colour). Resurrection tints its own water with it in place of its blue.
	void LevelScriptLoader::setWaterGradient(std::uint8_t red1, std::uint8_t green1, std::uint8_t blue1, std::uint8_t red2, std::uint8_t green2, std::uint8_t blue2) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->_waterColorTop = Vector3f(red1 / 255.0f, green1 / 255.0f, blue1 / 255.0f);
		_this->_levelHandler->_waterColorBottom = Vector3f(red2 / 255.0f, green2 / 255.0f, blue2 / 255.0f);
	}
	void LevelScriptLoader::setWaterGradientFromColors(jjPALCOLOR color1, jjPALCOLOR color2) {
		setWaterGradient(color1.red, color1.green, color1.blue, color2.red, color2.green, color2.blue);
	}
	void LevelScriptLoader::setWaterGradientToTBG() {
		// From palette entries 176 and 207, the usual textured background colours
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		const jjPALCOLOR& c1 = _this->jjPalette.getConstColor(176);
		const jjPALCOLOR& c2 = _this->jjPalette.getConstColor(207);
		setWaterGradient(c1.red, c1.green, c1.blue, c2.red, c2.green, c2.blue);
	}
	void LevelScriptLoader::resetWaterGradient() {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->_waterColorTop = Vector3f(0.4f, 0.6f, 0.8f);
		_this->_levelHandler->_waterColorBottom = Vector3f(0.4f, 0.6f, 0.8f);
	}

	void LevelScriptLoader::triggerRock(std::uint8_t id) {

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		std::uint8_t eventParams[] = { id };
		_this->_levelHandler->BroadcastTriggeredEvent(nullptr, EventType::RollingRockTrigger, eventParams);
	}

	void LevelScriptLoader::cycleTo(const String& filename, bool warp, bool fast) {
		// Extended: a level next to this one, or `episode/level` as this engine names them
		StringView name = filename;
		if (name.size() > 4 && StringUtils::equalsIgnoreCase(name.exceptPrefix(name.size() - 4), ".j2l"_s)) {
			name = name.exceptSuffix(4);
		}
		if (name.empty() || !IsScriptFileNameSafe(name)) {
			return;
		}
		ExitType exitType = (warp ? ExitType::Warp : ExitType::Normal);
		if (fast) {
			exitType |= ExitType::FastTransition;
		}
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->BeginLevelChange(nullptr, exitType, StringUtils::lowercase(name));
	}
	void LevelScriptLoader::jjNxt(bool warp, bool fast)
	{
		ExitType exitType = (warp ? ExitType::Warp : ExitType::Normal);
		if (fast) {
			exitType |= ExitType::FastTransition;
		}

		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->BeginLevelChange(nullptr, exitType, {});
	}

	bool getEnabledTeam(std::uint8_t team) {
		// TODO: online team games; JJ2+ has blue and red on by default
		return (team < 2);
	}

	// Extended: nCine keys and the Windows virtual key codes scripts ask for
	static constexpr struct { Keys Key; std::uint8_t Code; } VirtualKeys[] = {
		{ Keys::Backspace, 0x08 },
		{ Keys::Tab, 0x09 },
		{ Keys::Return, 0x0d },
		{ Keys::Escape, 0x1b },
		{ Keys::Space, 0x20 },
		{ Keys::Quote, 0xde },
		{ Keys::Plus, 0xbb },
		{ Keys::Comma, 0xbc },
		{ Keys::Minus, 0xbd },
		{ Keys::Period, 0xbe },
		{ Keys::Slash, 0xbf },
		{ Keys::D0, 0x30 },
		{ Keys::D1, 0x31 },
		{ Keys::D2, 0x32 },
		{ Keys::D3, 0x33 },
		{ Keys::D4, 0x34 },
		{ Keys::D5, 0x35 },
		{ Keys::D6, 0x36 },
		{ Keys::D7, 0x37 },
		{ Keys::D8, 0x38 },
		{ Keys::D9, 0x39 },
		{ Keys::Semicolon, 0xba },
		{ Keys::LeftBracket, 0xdb },
		{ Keys::Backslash, 0xdc },
		{ Keys::RightBracket, 0xdd },
		{ Keys::Backquote, 0xc0 },
		{ Keys::A, 0x41 },
		{ Keys::B, 0x42 },
		{ Keys::C, 0x43 },
		{ Keys::D, 0x44 },
		{ Keys::E, 0x45 },
		{ Keys::F, 0x46 },
		{ Keys::G, 0x47 },
		{ Keys::H, 0x48 },
		{ Keys::I, 0x49 },
		{ Keys::J, 0x4a },
		{ Keys::K, 0x4b },
		{ Keys::L, 0x4c },
		{ Keys::M, 0x4d },
		{ Keys::N, 0x4e },
		{ Keys::O, 0x4f },
		{ Keys::P, 0x50 },
		{ Keys::Q, 0x51 },
		{ Keys::R, 0x52 },
		{ Keys::S, 0x53 },
		{ Keys::T, 0x54 },
		{ Keys::U, 0x55 },
		{ Keys::V, 0x56 },
		{ Keys::W, 0x57 },
		{ Keys::X, 0x58 },
		{ Keys::Y, 0x59 },
		{ Keys::Z, 0x5a },
		{ Keys::Delete, 0x2e },
		{ Keys::NumPad0, 0x60 },
		{ Keys::NumPad1, 0x61 },
		{ Keys::NumPad2, 0x62 },
		{ Keys::NumPad3, 0x63 },
		{ Keys::NumPad4, 0x64 },
		{ Keys::NumPad5, 0x65 },
		{ Keys::NumPad6, 0x66 },
		{ Keys::NumPad7, 0x67 },
		{ Keys::NumPad8, 0x68 },
		{ Keys::NumPad9, 0x69 },
		{ Keys::NumPadPeriod, 0x6e },
		{ Keys::NumPadDivide, 0x6f },
		{ Keys::NumPadMultiply, 0x6a },
		{ Keys::NumPadMinus, 0x6d },
		{ Keys::NumPadPlus, 0x6b },
		{ Keys::NumPadEnter, 0x0d },
		{ Keys::Up, 0x26 },
		{ Keys::Down, 0x28 },
		{ Keys::Right, 0x27 },
		{ Keys::Left, 0x25 },
		{ Keys::Insert, 0x2d },
		{ Keys::Home, 0x24 },
		{ Keys::End, 0x23 },
		{ Keys::PageUp, 0x21 },
		{ Keys::PageDown, 0x22 },
		{ Keys::F1, 0x70 },
		{ Keys::F2, 0x71 },
		{ Keys::F3, 0x72 },
		{ Keys::F4, 0x73 },
		{ Keys::F5, 0x74 },
		{ Keys::F6, 0x75 },
		{ Keys::F7, 0x76 },
		{ Keys::F8, 0x77 },
		{ Keys::F9, 0x78 },
		{ Keys::F10, 0x79 },
		{ Keys::F11, 0x7a },
		{ Keys::F12, 0x7b },
		{ Keys::F13, 0x7c },
		{ Keys::F14, 0x7d },
		{ Keys::F15, 0x7e },
		{ Keys::NumLock, 0x90 },
		{ Keys::CapsLock, 0x14 },
		{ Keys::ScrollLock, 0x91 },
		{ Keys::RShift, 0x10 },
		{ Keys::RShift, 0xa1 },
		{ Keys::LShift, 0x10 },
		{ Keys::LShift, 0xa0 },
		{ Keys::RCtrl, 0x11 },
		{ Keys::RCtrl, 0xa3 },
		{ Keys::LCtrl, 0x11 },
		{ Keys::LCtrl, 0xa2 },
		{ Keys::RAlt, 0x12 },
		{ Keys::RAlt, 0xa5 },
		{ Keys::LAlt, 0x12 },
		{ Keys::LAlt, 0xa4 },
		{ Keys::RSuper, 0x5c },
		{ Keys::LSuper, 0x5b },
		{ Keys::PrintScreen, 0x2c },
		{ Keys::Pause, 0x13 },
		{ Keys::Menu, 0x5d },
		{ Keys::Equals, 0xbb },
	};

	bool LevelScriptLoader::getKeyDown(std::uint8_t key) {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		for (const auto& k : VirtualKeys) {
			if (k.Code == key && _this->_levelHandler->_pressedKeys[(std::size_t)k.Key]) {
				return true;
			}
		}
		return false;
	}
	std::int32_t getCursorX() {
		//noop();
		return 0;
	}
	std::int32_t getCursorY() {
		//noop();
		return 0;
	}

	bool LevelScriptLoader::jjMusicLoad(const String& filename, bool forceReload, bool temporary) {
		// As JJ2+ 6.6d (st178): true when the file is there and isn't the music already (by name, case ignored)
		// unless forceReload, whatever is in it; the name jjMusicFileName gives is the last one loaded not temporary,
		// in lower case. Nothing changes when it is false.
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		String name = StringUtils::lowercase(filename);
		if (filename.empty() || (!forceReload && name == _this->ScriptMusicFileName())) {
			return false;
		}
		if (ContentResolver::Get().FindMusicPath(filename).empty()) {
			return false;
		}
#if defined(WITH_AUDIO)
		_this->_levelHandler->BeginPlayMusic(filename, !temporary, true);
#endif
		if (!temporary) {
			_this->_musicFileName = name;
			_this->_musicFileNameSet = true;
		}
		return true;
	}
	void LevelScriptLoader::jjMusicStop() {

#if defined(WITH_AUDIO)
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		if (_this->_levelHandler->_music != nullptr) {
			_this->_levelHandler->_music->stop();
		}
#endif
	}
	void LevelScriptLoader::jjMusicPlay() {

#if defined(WITH_AUDIO)
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		if (_this->_levelHandler->_music != nullptr) {
			_this->_levelHandler->_music->play();
		}
#endif
	}
	void LevelScriptLoader::GetHelpPages(SmallVector<UI::Menu::HelpPage, 0>& pages)
	{
		asIScriptEngine* engine = GetEngine();
		asITypeInfo* arrayType = engine->GetTypeInfoByDecl("array<jjHELPPAGE@>");
		if (arrayType == nullptr) {
			return;
		}
		CScriptArray* list = CScriptArray::Create(arrayType);
		jjHELPPAGE* defaultPage = MakeDefaultHelpPage(gameMode, customMode);
		list->InsertLast(&defaultPage);
		defaultPage->Release();

		if (asIScriptFunction* func = GetMainModule()->GetFunctionByDecl("void onHelp(array<jjHELPPAGE@>&)")) {
			OnBeforeScriptCall();
			asIScriptContext* ctx = engine->RequestContext();
			ctx->Prepare(func);
			ctx->SetArgAddress(0, list);
			if (ctx->Execute() == asEXECUTION_EXCEPTION) {
				LOGE("An exception \"{}\" occurred in \"{}\"", ctx->GetExceptionString(), ctx->GetExceptionFunction()->GetDeclaration());
			}
			engine->ReturnContext(ctx);
			OnAfterScriptCall();
		}

		std::int32_t paletteOffset = GetSpritePaletteOffset(true, 0, 0);
		for (std::uint32_t i = 0; i < list->GetSize(); i++) {
			const jjHELPPAGE* page = *(jjHELPPAGE* const*)list->At(i);
			if (page == nullptr) {
				continue;
			}
			UI::Menu::HelpPage& out = pages.emplace_back();
			out.Title = Compatibility::JJ2Strings::RecodeString(page->title, true, false, true);
			for (const jjHELPPARAGRAPH* p : page->paragraphs) {
				UI::Menu::HelpParagraph& para = out.Paragraphs.emplace_back();
				para.Text = Compatibility::JJ2Strings::RecodeString(p->text, false, false, true);
				para.Position = (std::uint8_t)p->position;
				para.Size = (std::uint8_t)p->textSize;
				para.Align = (std::uint8_t)p->textAlignment;
				para.PaletteOffset = paletteOffset;
				if (p->frame != nullptr) {
					para.Frames.push_back(_animTable->GetGraphics(p->frame));
				} else if (p->animation != nullptr) {
					for (std::uint32_t k = 0; k < p->animation->frameCount; k++) {
						para.Frames.push_back(_animTable->GetGraphics(p->animation->FirstFrame + k));
					}
					para.Fps = (float)p->animation->fps;
				}
				if (!para.Frames.empty() && para.Frames[0] == nullptr) {
					para.Frames.clear();
				}
			}
		}
		list->Release();
	}

	void LevelScriptLoader::jjMusicPause() {

#if defined(WITH_AUDIO)
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		if (_this->_levelHandler->_music != nullptr) {
			// (it stopped the music, which jjMusicResume() then never went on with)
			_this->_levelHandler->_music->pause();
		}
#endif
	}
	void LevelScriptLoader::jjMusicResume() {

#if defined(WITH_AUDIO)
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		if (_this->_levelHandler->_music != nullptr && _this->_levelHandler->_music->isPaused()) {
			_this->_levelHandler->_music->play();
		}
#endif
	}

	LevelScriptLoader::~LevelScriptLoader()
	{
		// The script objects outlive the loader (the level's actors go after it), and so would the script behaviors
		// their jjOBJs hold (copied from the presets): let go of them while the engine is still there, else its GC
		// reports them at shutdown ("GC cannot destroy ... ref count is -1", jazz-otj)
		for (auto& pair : _scriptObjects) {
			if (auto actor = pair.second.lock()) {
				if (auto* wrapper = runtime_cast<Legacy::ScriptLegacyObject>(actor.get())) {
					wrapper->GetObject()->behavior = 0u;
				}
			}
		}
		for (auto& pair : _nativeObjects) {
			pair.second.Object->behavior = 0u;
		}
		for (auto& pair : _slotObjects) {
			pair.second->behavior = 0u;
		}
		// A behavior class often keeps a handle to the preset it is the behavior of (jazz-otj's Jazz1::Enemy): a cycle
		// through jjOBJ, which the GC cannot see, until the preset lets go of its behavior
		for (auto* preset : _presets) {
			if (preset != nullptr) {
				preset->behavior = 0u;
			}
		}
		for (auto& pair : _playerBackingStore) {
			pair.second->SetTimerCallback(nullptr);
		}
		for (auto offset : _shiftedPalettes) {
			if (offset > 0) {
				ContentResolver::Get().ReleasePaletteOffset(offset);
			}
		}
		for (auto*& preset : _presets) {
			if (preset != nullptr) {
				preset->Release();
				preset = nullptr;
			}
		}
		for (auto& pair : _nativeObjects) {
			pair.second.Object->_nativeActive = false;
			pair.second.Object->Release();
		}
		for (auto& pair : _slotObjects) {
			pair.second->Release();
		}
		// Release the reference each cached jjLAYER proxy holds (the script side may still hold its own references)
		for (auto& pair : _layerProxies) {
			if (pair.second != nullptr) {
				pair.second->Release();
			}
		}
	}

	// JJ2+ knows more speed models than the engine; two of them differ only in what JJ2Level does with the speeds
	static std::int32_t ToScriptSpeedModel(Tiles::LayerSpeedModel model) {
		switch (model) {
			case Tiles::LayerSpeedModel::AlwaysOnTop: return 1;
			case Tiles::LayerSpeedModel::FitLevel: return 4;
			case Tiles::LayerSpeedModel::SpeedMultipliers: return 5;
			default: return 0;
		}
	}
	static Tiles::LayerSpeedModel FromScriptSpeedModel(std::int32_t model) {
		switch (model) {
			case 1: return Tiles::LayerSpeedModel::AlwaysOnTop;
			case 4: return Tiles::LayerSpeedModel::FitLevel;
			case 5: return Tiles::LayerSpeedModel::SpeedMultipliers;
			default: return Tiles::LayerSpeedModel::Default;
		}
	}

	std::int32_t LevelScriptLoader::MapScriptLayer(std::int32_t jj2Layer)
	{
		auto* tileMap = _levelHandler->_tileMap.get();
		if (tileMap == nullptr) {
			return -1;
		}
		tileMap->PrepareScriptLayers(GetOriginalData());
		return tileMap->MapJJ2Layer(jj2Layer);
	}

	Legacy::jjLAYER* LevelScriptLoader::FindLayer(std::int32_t jj2Layer)
	{
		Legacy::jjLAYER* layer = GetLayerProxy(MapScriptLayer(jj2Layer));
		if (layer != nullptr) {
			layer->Release();	// _layerProxies keeps it
		}
		return layer;
	}

	Legacy::jjLAYER* LevelScriptLoader::CreateLayer(std::int32_t width, std::int32_t height)
	{
		MapScriptLayer(4);
		auto* tileMap = _levelHandler->_tileMap.get();
		// Scripts can make new layers all the time, so one that nothing refers to anymore is used again
		std::int32_t index = -1;
		for (std::int32_t i = 0; i < (std::int32_t)_scriptLayers.size() && index < 0; i++) {
			auto it = _layerProxies.find(_scriptLayers[i]);
			if (it != _layerProxies.end() && it->second->_refCount == 1 && tileMap->_layers[_scriptLayers[i]].Excluded) {
				index = _scriptLayers[i];
				it->second->Release();
				_layerProxies.erase(it);
				tileMap->ResetScriptLayer(index, width, height);
			}
		}
		if (index < 0) {
			index = tileMap->AddScriptLayer(width, height);
			_scriptLayers.push_back(index);
		}
		return GetLayerProxy(index);
	}

	Legacy::jjLAYER* LevelScriptLoader::GetLayerProxy(std::int32_t index)
	{
		auto tileMap = _levelHandler->_tileMap.get();
		if (tileMap == nullptr || index < 0 || index >= (std::int32_t)tileMap->_layers.size()) {
			return nullptr;
		}

		Legacy::jjLAYER* layer;
		auto it = _layerProxies.find(index);
		if (it != _layerProxies.end()) {
			layer = it->second;
		} else {
			// First access: create the proxy and populate it from the engine layer
			void* mem = asAllocMem(sizeof(Legacy::jjLAYER));
			layer = new(mem) Legacy::jjLAYER();
			layer->_layerIndex = index;

			const auto& src = tileMap->_layers[index];
			layer->width = src.LayoutSize.X;
			layer->widthReal = Legacy::RealLayerWidth(src.LayoutSize.X, src.Description.RepeatX && src.HasTileMap);
			layer->widthRounded = (layer->widthReal + 3) / 4;
			layer->height = src.LayoutSize.Y;
			layer->xSpeed = src.Description.SpeedX;
			layer->ySpeed = src.Description.SpeedY;
			layer->xAutoSpeed = src.Description.AutoSpeedX;
			layer->yAutoSpeed = src.Description.AutoSpeedY;
			layer->xOffset = src.Description.OffsetX;
			layer->yOffset = src.Description.OffsetY;
			layer->tileWidth = src.Description.RepeatX;
			layer->tileHeight = src.Description.RepeatY;
			layer->SpeedModeX = ToScriptSpeedModel(src.Description.SpeedModelX);
			layer->SpeedModeY = ToScriptSpeedModel(src.Description.SpeedModelY);
			layer->hasTileMap = src.HasTileMap;
			layer->hasTiles = src.Visible;
			layer->limitVisibleRegion = src.Description.UseInherentOffset;
			layer->textureSurface = (src.Description.RendererType >= Tiles::LayerRendererType::Sky ? 1 : 0);
			if (src.Description.RendererType >= Tiles::LayerRendererType::Sky) {
				// A sky has the level's texture settings: its color and stars (the alpha), as the converter keeps them
				const Vector4f& color = src.Description.Color;
				layer->textureParams.red = (std::uint8_t)std::round(color.X * 255.0f);
				layer->textureParams.green = (std::uint8_t)std::round(color.Y * 255.0f);
				layer->textureParams.blue = (std::uint8_t)std::round(color.Z * 255.0f);
				layer->textureParams.option = (color.W > 0.0f);
			}

			// The conversion changes some of it to get the same picture
			static constexpr std::int32_t Angles[] = { -512, -256, 0, 0, 0, 256, 512, 768 };
			static constexpr std::int32_t Radii[] = { 4, 3, 0, 0, 2, 2, 1, 1 };
			std::int32_t number = 0;
			while (number < 8 && tileMap->MapJJ2Layer(number + 1) != index) {
				number++;
			}
			if (number < 8) {
				layer->rotationAngle = Angles[number];
				layer->rotationRadiusMultiplier = Radii[number];
			}
			if (auto* data = GetOriginalData()) {
				const Compatibility::JJ2OriginalData::Layer* original = (number < 8 && number < (std::int32_t)data->Layers.size() ? &data->Layers[number] : nullptr);
				for (const auto& other : data->Layers) {
					if (other.Index == index && number == 8) {
						original = &other;
					}
				}
				if (original != nullptr && original->Width == layer->width && original->Height == layer->height) {
					if (layer->SpeedModeX <= 1) {
						layer->xSpeed = original->SpeedX;
					}
					if (layer->SpeedModeY <= 1) {
						layer->ySpeed = original->SpeedY;
					}
					layer->xOffset = original->OffsetX;
					layer->yOffset = original->OffsetY;
					layer->_baseOffsetX = src.Description.OffsetX - original->OffsetX;
					layer->_baseOffsetY = src.Description.OffsetY - original->OffsetY;
					layer->_spriteMode = original->SpriteMode;
					layer->_spriteParam = original->SpriteParam;
					layer->rotationAngle = original->RotationAngle;
					layer->rotationRadiusMultiplier = original->RotationRadius;
					layer->textureParams.option |= (original->Flags & 0x10) != 0;
				}
			}
			if (number == 7 && layer->SpeedModeX == 0 && layer->SpeedModeY == 0) {
				layer->SpeedModeX = layer->SpeedModeY = 1;
			}

			layer->RememberSynced();
			_layerProxies.emplace(index, layer);
			// The map keeps one reference; AddRef again below for the one we hand to the script
		}

		layer->AddRef();
		return layer;
	}

	void LevelScriptLoader::PushLayerProperties(Legacy::jjLAYER* layer, bool all)
	{
		auto tileMap = _levelHandler->_tileMap.get();
		if (tileMap == nullptr || layer->_layerIndex < 0 || layer->_layerIndex >= (std::int32_t)tileMap->_layers.size()) {
			return;
		}
		// Only what the script changed is written: the converted layer has values of its own for some of it
		auto& target = tileMap->_layers[layer->_layerIndex];
		auto& desc = target.Description;
		const auto& synced = layer->_synced;
		auto axis = [&](std::int32_t model, float speed, float autoSpeed, float offset, const Legacy::jjLAYER::SyncedAxis& last,
				Tiles::LayerSpeedModel& outModel, float& outSpeed, float& outAutoSpeed, float& outOffset, float& base, float& autoScrolled) {
			if (all || model != last.Model || speed != last.Speed || autoSpeed != last.AutoSpeed) {
				if (all || model != last.Model) {
					outModel = FromScriptSpeedModel(model);
					outOffset -= base;
					base = 0.0f;
				}
				bool noSpeed = (model == 4 || (model <= 1 && layer->textureSurface == 0 && autoSpeed != 0.0f));
				outSpeed = (noSpeed ? 0.0f : speed);
				outAutoSpeed = (model == 4 ? 0.0f : autoSpeed);
			}
			if (all || offset != last.Offset) {
				// (the offset the script gives starts the auto scrolling over)
				outOffset = offset + base;
				autoScrolled = 0.0f;
			}
		};
		axis(layer->SpeedModeX, layer->xSpeed, layer->xAutoSpeed, layer->xOffset, synced.X,
			desc.SpeedModelX, desc.SpeedX, desc.AutoSpeedX, desc.OffsetX, layer->_baseOffsetX, target.AutoScrolled.X);
		axis(layer->SpeedModeY, layer->ySpeed, layer->yAutoSpeed, layer->yOffset, synced.Y,
			desc.SpeedModelY, desc.SpeedY, desc.AutoSpeedY, desc.OffsetY, layer->_baseOffsetY, target.AutoScrolled.Y);
		desc.RepeatX = layer->tileWidth;
		desc.RepeatY = layer->tileHeight;
		desc.UseInherentOffset = layer->limitVisibleRegion;
		target.HasTileMap = layer->hasTileMap;

		// Extended: how a script has the layer drawn as a texture effect
		auto& texture = target.Texture;
		texture.Surface = (std::uint8_t)layer->textureSurface;
		texture.Style = (std::uint8_t)layer->_textureStyle;
		const auto& params = layer->textureParams;
		texture.ParamX = params.x;
		texture.ParamY = params.y;
		texture.Red = params.red;
		texture.Green = params.green;
		texture.Blue = params.blue;
		texture.Option = params.option;
		texture.Fade = params.fade;
		texture.Ticks = GetGameTicks();
		texture.InnerSpeedX = layer->xInnerSpeed;
		texture.InnerSpeedY = layer->yInnerSpeed;
		texture.InnerAutoSpeedX = layer->xInnerAutoSpeed;
		texture.InnerAutoSpeedY = layer->yInnerAutoSpeed;
		if (texture.Style == Tiles::LayerTexture::Menu && texture.Surface != 0 && !tileMap->HasMenuTextures()) {
			// JJ2's menu pictures, from the original Data.j2d (as JJ2+ reads them)
			Compatibility::JJ2Data data;
			String path = FindOriginalFile("Data.j2d"_s);
			if (!path.empty() && data.Open(path, false)) {
				const std::uint8_t* found[3] = {};
				for (auto& item : data.Items) {
					std::int32_t slot = (item.Filename == "Menu.Texture.16x16"_s && item.Size == 16 * 16 ? 0
						: item.Filename == "Menu.Texture.32x32"_s && item.Size == 32 * 32 ? 1
						: item.Filename == "Menu.Texture.128x128"_s && item.Size == 128 * 128 ? 2 : -1);
					if (slot >= 0) {
						found[slot] = item.Blob.get();
					}
				}
				if (found[0] != nullptr && found[1] != nullptr && found[2] != nullptr) {
					tileMap->SetMenuTextures(found[0], found[1], found[2]);
				}
			}
		}

		if (all || layer->_spriteMode != synced.SpriteMode || layer->_spriteParam != synced.SpriteParam) {
			if (desc.RendererType < Tiles::LayerRendererType::Sky) {
				if (layer->_spriteMode == Legacy::spriteType_TINTED) {
					Colorf color = Legacy::PaletteIndexToColor(layer->_spriteParam, 1.0f);
					desc.RendererType = Tiles::LayerRendererType::Tinted;
					desc.Color = Vector4f(color.R, color.G, color.B, 1.0f);
				} else {
					desc.RendererType = Tiles::LayerRendererType::Default;
					desc.Color = Vector4f(1.0f, 1.0f, 1.0f, Legacy::SpriteModeToAlpha(layer->_spriteMode, layer->_spriteParam));
				}
			}
		}
		target.Visible = (layer->hasTiles && layer->_spriteMode != Legacy::spriteType_INVISIBLE);
		layer->RememberSynced();
	}

	void LevelScriptLoader::SyncLayerProperties()
	{
		auto tileMap = _levelHandler->_tileMap.get();
		if (tileMap == nullptr) {
			return;
		}
		for (auto& pair : _layerProxies) {
			Legacy::jjLAYER* layer = pair.second;
			PushLayerProperties(layer, false);
			// The engine advances the offsets of layers with an automatic speed itself, so reads have to stay live
			const auto& desc = tileMap->_layers[pair.first].Description;
			layer->xOffset = desc.OffsetX - layer->_baseOffsetX;
			layer->yOffset = desc.OffsetY - layer->_baseOffsetY;
			layer->RememberSynced();
		}
	}

	AudioBuffer* LevelScriptLoader::ResolveSampleBuffer(std::int32_t sampleId)
	{
#if defined(WITH_AUDIO)
		auto it = _scriptSamples.find(sampleId);
		if (it != _scriptSamples.end()) {
			// A cached null entry means the sample previously failed to load - don't keep retrying
			return it->second.get();
		}

		// The sample mapping is the same one the content pipeline uses to convert the original sound bank, so the
		// original sample index maps directly to the converted "Animations/{Category}/{Name}.wav" asset
		if (_sampleMapping == nullptr) {
			Compatibility::JJ2Version version = (versionTSF ? Compatibility::JJ2Version::TSF : Compatibility::JJ2Version::BaseGame);
			_sampleMapping = std::make_unique<Compatibility::AnimSetMapping>(Compatibility::AnimSetMapping::GetSampleMapping(version));
		}

		std::unique_ptr<AudioBuffer> buffer;
		auto* entry = _sampleMapping->GetByOrdinal((std::uint32_t)sampleId);
		if (entry != nullptr && entry->Category != Compatibility::AnimSetMapping::Discard && !entry->Name.empty()) {
			String path = String("Animations/"_s) + entry->Category + '/' + entry->Name + ".wav"_s;
			auto stream = ContentResolver::Get().OpenContentFile(path);
			if (stream->IsValid()) {
				buffer = std::make_unique<AudioBuffer>(std::move(stream), path);
			}
		}

		AudioBuffer* result = buffer.get();
		_scriptSamples.emplace(sampleId, std::move(buffer));
		return result;
#else
		return nullptr;
#endif
	}

	std::shared_ptr<AudioBufferPlayer> LevelScriptLoader::PlaySample(const Vector2f& pos, std::int32_t sampleId, std::int32_t volume, std::int32_t frequency, bool sourceRelative, std::int32_t loopChannel)
	{
#if defined(WITH_AUDIO)
		AudioBuffer* buffer = ResolveSampleBuffer(sampleId);
		if (buffer == nullptr) {
			return nullptr;
		}

		// JJ2 volume is roughly 0-64 (0x40 = full); frequency 0 means the sample's natural rate
		float gain = (volume <= 0 ? 0.0f : volume / 64.0f);
		float pitch = (frequency <= 0 || buffer->frequency() <= 0 ? 1.0f : (float)frequency / (float)buffer->frequency());

		auto player = _levelHandler->PlaySfx(nullptr, {}, buffer, Vector3f(pos.X, pos.Y, 0.0f), sourceRelative, gain, pitch);
		if (player != nullptr && loopChannel >= 0) {
			player->setLooping(true);

			auto prev = _loopedSamples.find(loopChannel);
			if (prev != _loopedSamples.end()) {
				if (prev->second != nullptr) {
					prev->second->stop();
				}
				prev->second = player;
			} else {
				_loopedSamples.emplace(loopChannel, player);
			}
		}
		return player;
#else
		return nullptr;
#endif
	}

	bool LevelScriptLoader::IsSampleLoaded(std::int32_t sampleId)
	{
		return ResolveSampleBuffer(sampleId) != nullptr;
	}

	bool LevelScriptLoader::LoadSample(std::int32_t sampleId, StringView path)
	{
#if defined(WITH_AUDIO)
		auto stream = OpenScriptFile(path);
		if (stream == nullptr || !stream->IsValid()) {
			return false;
		}
		auto buffer = std::make_unique<AudioBuffer>(std::move(stream), path);

		auto it = _scriptSamples.find(sampleId);
		if (it != _scriptSamples.end()) {
			it->second = std::move(buffer);
		} else {
			_scriptSamples.emplace(sampleId, std::move(buffer));
		}
		return true;
#else
		return false;
#endif
	}

	Resources::GenericGraphicResource* LevelScriptLoader::ResolveSpriteGraphic(std::int32_t setID, std::int32_t animation, std::int32_t frame)
	{
		if (setID < 0 || animation < 0 || frame < 0) {
			return nullptr;
		}
		auto& table = GetAnimTable();
		std::uint32_t first = table.GetFirstAnim((std::uint32_t)setID);
		return (first != 0 ? table.GetGraphics(table.GetCurFrame(first + animation, frame)) : nullptr);
	}

	AnimTable& LevelScriptLoader::GetAnimTable()
	{
		if (_animTable == nullptr) {
			_animTable = std::make_shared<AnimTable>();
			// The script engine lets go of its handles to the rows after this object is gone
			KeepAlive(_animTable);
		}
		return *_animTable;
	}

	std::int32_t LevelScriptLoader::AddObjectFromEvent(std::uint8_t eventId, float xPixel, float yPixel)
	{
		// A few original events are converted using import-time level context (tileset name, level name, ambient
		// light, game version); their converters dereference a JJ2Level that doesn't exist at runtime, so they can't
		// be spawned this way. They're level-structure events (checkpoints, end-of-level, scenery, lighting), not the
		// game objects scripts normally spawn.
		auto jj2Event = (Compatibility::JJ2Event)eventId;
		switch (jj2Event) {
			case Compatibility::JJ2Event::SAVE_POINT:
			case Compatibility::JJ2Event::SCENERY_DESTRUCT:
			case Compatibility::JJ2Event::AREA_EOL:
			case Compatibility::JJ2Event::AREA_EOL_WARP:
			case Compatibility::JJ2Event::AREA_SECRET_WARP:
			case Compatibility::JJ2Event::LIGHT_RESET:
			case Compatibility::JJ2Event::POWERUP_SWAP:
				return 0;
			default:
				break;
		}

		if (_eventConverter == nullptr) {
			_eventConverter = std::make_unique<Compatibility::EventConverter>();
		}

		auto result = _eventConverter->TryConvert(nullptr, jj2Event, 0);
		if (result.Type == EventType::Empty) {
			return 0;
		}

		auto actor = _levelHandler->EventSpawner()->SpawnEvent(result.Type, result.Params, Actors::ActorState::None,
			Vector3i((std::int32_t)xPixel, (std::int32_t)yPixel, ILevelHandler::MainPlaneZ));
		if (actor == nullptr) {
			return 0;
		}
		_levelHandler->AddActor(actor);
		std::int32_t id = RegisterScriptObject(actor);
		// A pickup a script adds stays where it is until something moves it, as JJ2's (st139)
		if (auto* collectible = runtime_cast<Actors::Collectibles::CollectibleBase>(actor.get())) {
			collectible->MakeUntouched();
		}

		// Extended: the object scripts see; what they write to it goes to the actor (see SyncNativeObjects())
		void* mem = asAllocMem(sizeof(Legacy::jjOBJ));
		auto* obj = new(mem) Legacy::jjOBJ();
		obj->objectID = (std::int16_t)id;
		ApplyPreset(obj, eventId);
		obj->_nativeActive = true;
		Vector2f pos = actor->GetPos();
		obj->xOrg = pos.X;
		obj->yOrg = pos.Y;
		auto& native = _nativeObjects[id];
		if (native.Object != nullptr) {
			native.Object->_nativeActive = false;
			native.Object->Release();
		}
		native.Object = obj;
		native.Actor = actor;
		KeepSlotObject(id, obj);
		PullNativeObject(native);
		return id;
	}

	void LevelScriptLoader::PullNativeObject(NativeObject& native)
	{
		auto actor = native.Actor.lock();
		if (actor == nullptr) {
			return;
		}
		auto* obj = native.Object;
		native.Pos = actor->_pos;
		native.Speed = actor->_speed;
		// A pickup a script added reads as JJ2's: STILL (13) where it rests (it bobs only as it is drawn), FLOAT (20)
		// once loose, when the jjOBJ is what moves it (StepFloatingPickup())
		if (native.Float != 0) {
			native.Pos = actor->_pos;
			obj->state = (native.Float == 1 ? 13 : 20);
			native.Speed = Vector2f(obj->xSpeed, obj->ySpeed);
			native.Energy = obj->energy;
			return;
		}
		auto* collectible = runtime_cast<Actors::Collectibles::CollectibleBase>(actor.get());
		if (collectible != nullptr && collectible->IsUntouched()) {
			native.Pos.Y = collectible->GetRestingY();
			Vector2f knock = collectible->TakeKnock();
			native.Speed = (knock != Vector2f::Zero ? knock : Vector2f::Zero);
			obj->state = 13;
		}
		// (a pickup has no energy in JJ2, st151: nothing hurts it)
		native.Energy = (collectible != nullptr ? 0 : (std::int8_t)std::clamp(actor->_health, -128, 127));
		obj->xPos = native.Pos.X;
		obj->yPos = native.Pos.Y;
		obj->xSpeed = native.Speed.X;
		obj->ySpeed = native.Speed.Y;
		obj->energy = native.Energy;
	}

	void LevelScriptLoader::PullNativeObjects()
	{
		for (auto it = _nativeObjects.begin(); it != _nativeObjects.end(); ) {
			if (it->second.Actor.expired()) {
				it->second.Object->_nativeActive = false;
				it->second.Object->Release();
				it = _nativeObjects.erase(it);
			} else {
				PullNativeObject(it->second);
				++it;
			}
		}
	}

	void LevelScriptLoader::RemoveNativeObject(Actors::ActorBase* actor)
	{
		actor->SetState(Actors::ActorState::IsDestroyed, true);
	}

	ScriptParticles& LevelScriptLoader::GetParticles()
	{
		if (_particles == nullptr) {
			_particles = std::make_unique<ScriptParticles>();
		}
		return *_particles;
	}

	void LevelScriptLoader::UpdateParticles()
	{
		if (_particles == nullptr) {
			return;
		}
		Vector2f corner = {};
		Vector2i size = _levelHandler->GetViewSize();
		auto players = _levelHandler->GetPlayers();
		if (size.X > 0 && size.Y > 0) {
			if (!players.empty()) {
				corner = _levelHandler->GetCameraPos(players[0]);
			}
			corner -= Vector2f((float)(size.X / 2), (float)(size.Y / 2));
		} else {
			// Without a screen: JJ2's own, around the player
			if (!players.empty()) {
				Vector2f pos = players[0]->GetPos();
				corner = Vector2f(std::max(pos.X - 320.0f, 0.0f), std::max(pos.Y - 240.0f, 0.0f));
			}
			size = Vector2i(640, 480);
		}
		_particles->Step([this](std::int32_t x, std::int32_t y) {
			TileCollisionParams params = { TileDestructType::None, false };
			return !_levelHandler->TileMap()->IsTileEmpty(AABBf((float)x, (float)y, (float)x, (float)y), params);
		}, corner.X, corner.Y, (float)size.X, (float)size.Y);
	}

	void LevelScriptLoader::HandOverNativeObjects()
	{
		SmallVector<std::int32_t, 8> ids;
		for (auto& pair : _nativeObjects) {
			asIScriptFunction* func = pair.second.Object->behavior;
			asIScriptObject* obj = pair.second.Object->behavior;
			if ((func != nullptr || obj != nullptr) && !pair.second.Actor.expired()) {
				ids.push_back(pair.first);
			}
		}
		// (in the objects' order, whatever that of the map is)
		std::sort(ids.begin(), ids.end());
		for (std::int32_t id : ids) {
			auto it = _nativeObjects.find(id);
			auto* obj = it->second.Object;
			if (auto actor = it->second.Actor.lock()) {
				actor->SetState(Actors::ActorState::IsDestroyed, true);
			}
			_nativeObjects.erase(it);
			obj->_nativeActive = false;
			HostScriptObject(obj, id);
		}
	}

	void LevelScriptLoader::OnEmitLights(SmallVectorImpl<LightEmitter>& lights)
	{
		for (auto& pair : _nativeObjects) {
			auto* obj = pair.second.Object;
			if (obj->lightType != 0) {
				if (auto actor = pair.second.Actor.lock()) {
					EmitScriptLight(lights, obj->lightType, obj->light, actor->_pos, (std::uint32_t)_levelHandler->GetElapsedFrames() + (std::uint32_t)pair.first);
				}
			}
		}
	}

	void LevelScriptLoader::PushNativeObjects()
	{
		HandOverNativeObjects();
		for (auto& pair : _nativeObjects) {
			auto& native = pair.second;
			auto actor = native.Actor.lock();
			if (actor == nullptr) {
				continue;
			}
			auto* obj = native.Object;
			if (obj->xPos != native.Pos.X || obj->yPos != native.Pos.Y) {
				actor->MoveInstantly(Vector2f(obj->xPos, obj->yPos), Actors::MoveType::Absolute | Actors::MoveType::Force);
			}
			auto* collectible = runtime_cast<Actors::Collectibles::CollectibleBase>(actor.get());
			if (native.Float != 0) {
				// (the jjOBJ moves it)
			} else if (collectible != nullptr && collectible->IsUntouched() && (obj->xSpeed != 0.0f || obj->ySpeed != 0.0f)) {
				// a still pickup given a speed (by the script or a bullet) is knocked loose, as in JJ2
				collectible->LetScriptMove();
				native.Float = 1;
			} else {
				if (obj->xSpeed != native.Speed.X) {
					actor->_speed.X = obj->xSpeed;
				}
				if (obj->ySpeed != native.Speed.Y) {
					actor->_speed.Y = obj->ySpeed;
				}
			}
			if (obj->energy != native.Energy) {
				if (obj->energy > 0) {
					actor->_health = obj->energy;
				} else {
					actor->DecreaseHealth(INT32_MAX);
				}
			}
			PullNativeObject(native);
		}
	}

	Actors::ActorBase* LevelScriptLoader::GetScriptObject(std::int32_t objectId)
	{
		auto it = _scriptObjects.find(objectId);
		if (it == _scriptObjects.end()) {
			return nullptr;
		}
		// Returns nullptr if the actor has since been destroyed (the registry holds only weak references)
		return it->second.lock().get();
	}

	std::int32_t LevelScriptLoader::AddScriptControlledObject(std::uint8_t eventId, float xPixel, float yPixel, asIScriptFunction* behaviorFunc)
	{
		// The script-facing object; one reference is created here and handed to the hosting actor
		void* mem = asAllocMem(sizeof(Legacy::jjOBJ));
		auto* obj = new(mem) Legacy::jjOBJ();
		ApplyPreset(obj, eventId);
		obj->xPos = obj->xOrg = xPixel;
		obj->yPos = obj->yOrg = yPixel;
		if (behaviorFunc != nullptr) {
			obj->behavior = behaviorFunc;
		}

		return HostScriptObject(obj, 0);
	}

	std::int32_t LevelScriptLoader::AddObjectFromPreset(std::uint8_t eventId, float xPixel, float yPixel, std::uint16_t creatorID, std::uint32_t creatorType)
	{
		Legacy::jjOBJ* preset = _presets[eventId];
		if (preset == nullptr) {
			return -1;
		}
		asIScriptFunction* func = preset->behavior;
		asIScriptObject* object = preset->behavior;
		if (func == nullptr && object == nullptr) {
			return -1;
		}
		void* mem = asAllocMem(sizeof(Legacy::jjOBJ));
		auto* obj = new(mem) Legacy::jjOBJ();
		obj->CopyPresetFrom(preset);
		obj->eventID = eventId;
		obj->xPos = obj->xOrg = xPixel;
		obj->yPos = obj->yOrg = yPixel;
		obj->_creatorID = creatorID;
		obj->_creatorType = creatorType;
		std::int32_t id = HostScriptObject(obj, 0);
		// JJ2 runs the behavior right away (the one of the JJ1 conversions doesn't know the object yet)
		if (func == nullptr || StringView(func->GetName()) != "jj1Behavior"_s) {
			if (auto* wrapper = runtime_cast<Legacy::ScriptLegacyObject>(GetScriptObject(id))) {
				wrapper->RunBehavior(true);
			}
		}
		return id;
	}

	std::int32_t LevelScriptLoader::HostScriptObject(Legacy::jjOBJ* obj, std::int32_t id)
	{
		float xPos = obj->xPos, yPos = obj->yPos, xOrg = obj->xOrg, yOrg = obj->yOrg;
		auto wrapper = std::make_shared<Legacy::ScriptLegacyObject>(this, obj);
		wrapper->OnActivated(Actors::ActorActivationDetails(_levelHandler,
			Vector3i((std::int32_t)xPos, (std::int32_t)yPos, ILevelHandler::MainPlaneZ)));
		_levelHandler->AddActor(wrapper);

		if (id != 0) {
			obj->xPos = xPos;
			obj->yPos = yPos;
			obj->xOrg = xOrg;
			obj->yOrg = yOrg;
			_scriptObjects[id] = std::weak_ptr<Actors::ActorBase>(wrapper);
		} else {
			id = RegisterScriptObject(wrapper);
		}
		obj->objectID = (std::int16_t)id;
		KeepSlotObject(id, obj);
		return id;
	}

	void LevelScriptLoader::KeepSlotObject(std::int32_t id, Legacy::jjOBJ* obj)
	{
		if (id <= 0) {
			return;
		}
		obj->AddRef();
		auto it = _slotObjects.find(id);
		if (it != _slotObjects.end()) {
			it->second->Release();
			it->second = obj;
		} else {
			_slotObjects.emplace(id, obj);
		}
	}

	std::int32_t LevelScriptLoader::RegisterScriptObject(const std::shared_ptr<Actors::ActorBase>& actor)
	{
		// JJ2 numbers objects 1 .. jjObjectMax - 1 and reuses the numbers of objects that are gone; scripts keep
		// arrays of jjObjectMax entries indexed by them
		for (std::int32_t id = 1; id < jjObjectMax; id++) {
			auto it = _scriptObjects.find(id);
			if (it == _scriptObjects.end() || it->second.expired()) {
				_scriptObjects[id] = std::weak_ptr<Actors::ActorBase>(actor);
				if (id >= jjObjectCount) {
					jjObjectCount = id + 1;
				}
				return id;
			}
		}
		return 0;
	}

	// The vars of the presets that have any, read from JJ2+ 6.6d (st142): { event, var, value }. var[3] of a bullet
	// is its gun, var[6] its kind (2 fire, 4 laser, 8 powered up, 16 not ended by a hit...); var[0] of a gem its colour
	static const std::int32_t PresetVars[][3] = {
		{1,3,1},{2,3,2},{3,3,3},{4,3,4},{5,3,5},{6,3,6},{6,6,2},{7,3,8},
		{7,6,16},{8,1,40},{8,3,9},{8,6,2},{9,3,1},{9,6,8},{10,3,2},{10,6,8},
		{11,3,3},{11,6,8},{12,3,4},{12,6,8},{13,3,5},{13,6,8},{14,3,6},{14,6,10},
		{15,3,8},{15,6,24},{16,1,32},{16,3,9},{16,6,10},{17,3,6},{17,6,2},{18,3,1},
		{18,6,8},{19,3,1},{19,6,8},{25,0,1},{26,3,8},{26,6,14},{28,0,-1},{33,3,2},
		{34,3,1},{35,3,3},{36,3,4},{37,3,5},{38,3,6},{39,3,7},{40,3,8},{53,2,33},
		{53,3,2},{54,2,34},{54,3,1},{55,2,35},{55,3,3},{56,2,36},{56,3,4},{57,2,37},
		{57,3,5},{58,3,7},{60,2,-1},{63,0,1},{64,0,2},{65,0,3},{66,0,4},{67,0,1},
		{68,0,32768},{85,2,-1},{86,2,-1},{87,2,-1},{91,2,-1},{92,2,-1},{93,2,-1},{97,0,1},
		{98,0,2},{99,0,3},{132,3,1},{133,3,2},{134,3,3},{135,3,4},{136,3,5},{184,3,1},
		{200,0,200},{219,3,6},{220,3,7},{221,3,8},
	};

	void LevelScriptLoader::ApplyPreset(Legacy::jjOBJ* obj, std::uint8_t eventId)
	{
		for (auto& v : PresetVars) {
			if (v[0] == eventId) {
				obj->set_var(v[1], v[2]);
			}
		}
		const ObjectPreset& p = ObjectPresets[eventId];
		AnimTable& anims = GetAnimTable();
		auto anim = [&anims](std::uint8_t set, std::int32_t n) {
			return (set != 255 ? anims.GetFirstAnim(set) : 0) + n;
		};
		obj->eventID = eventId;
		obj->energy = p.Energy;
		obj->points = p.Points;
		obj->curAnim = (std::int16_t)anim(p.AnimSet, p.Anim);
		obj->curFrame = (p.AnimSet != 255 ? anims.GetCurFrame(obj->curAnim, p.Frame) : 0);
		obj->frameID = p.FrameId;
		obj->direction = p.Direction;
		obj->lightType = p.LightType;
		obj->light = p.Light;
		obj->_bulletHandling = p.BulletHandling;
		obj->_playerHandling = p.PlayerHandling;
		obj->_isTarget = (p.Flags & 1) != 0;
		obj->_freezable = (p.Flags & 2) != 0;
		// The presets with a freeze in JJ2+ 6.6d (st138): ICEBULLET, ICEBULLETPU, the frozen spring
		obj->freeze = (eventId == 3 ? 200 : (eventId == 11 ? 254 : (eventId == 60 ? 255 : 0)));
		obj->_blastable = (p.Flags & 4) != 0;
		obj->_triggersTNT = (p.Flags & 8) != 0;
		obj->_deactivates = (p.Flags & 16) != 0;
		obj->_scriptedCollisions = (p.Flags & 32) != 0;
		// (measured in JJ2+ 6.6d: of the presets only the horizontal springs throw bullets back)
		obj->_ricochetProp = (eventId >= 91 && eventId <= 93);
		obj->killAnim = (std::int16_t)anim(p.KillSet, p.KillAnim);
		obj->special = anim(p.SpecialSet, p.Special);
		obj->animSpeed = p.AnimSpeed;
		obj->counter = p.Counter;
		obj->counterEnd = p.CounterEnd;
		obj->xSpeed = p.XSpeed;
		obj->ySpeed = p.YSpeed;
		obj->xAcc = p.XAcc;
		obj->yAcc = p.YAcc;
		obj->objType = p.ObjType;
		obj->noHit = p.NoHit;
		obj->behavior = p.Behavior;
	}

	// JJ2+'s handling of a hit, as measured in the real game (6.6d): `jjPLAYER::objectHit()`, `jjOBJ::objectHit()` and
	// the onObjectHit hooks of objects with scriptedCollisions. A built-in actor of the engine takes the hit as its own
	// damage; a script object gets JJ2's changes to its jjOBJ.
	namespace
	{
		constexpr std::uint32_t HandlingEnemy = 0, HandlingPickup = 5, HandlingSpecial = 8;
		constexpr std::uint32_t BulletHurt = 0, BulletIgnore = 1, BulletDestroy = 2;
		constexpr std::uint32_t CreatorPlayer = 32768;
	}

	Actors::ActorBase* LevelScriptLoader::GetNativeActor(Legacy::jjOBJ* obj)
	{
		auto it = _nativeObjects.find(obj->objectID);
		if (it == _nativeObjects.end() || it->second.Object != obj) {
			return nullptr;
		}
		return it->second.Actor.lock().get();
	}

	bool LevelScriptLoader::CallObjectHitHook(Legacy::jjOBJ* obj, Legacy::jjOBJ* bullet, Legacy::jjPLAYER* player, std::int32_t force)
	{
		asIScriptEngine* engine = GetEngine();
		// The method of the object's behavior class first; the global hook when there is none or it says false
		if (asIScriptObject* behaviorObj = obj->behavior) {
			asIScriptFunction* method = behaviorObj->GetObjectType()->GetMethodByDecl("bool onObjectHit(jjOBJ@, jjOBJ@, jjPLAYER@, int)");
			if (method != nullptr) {
				behaviorObj->AddRef();	// (the hit may change obj.behavior, see RunBehavior())
				asIScriptContext* ctx = engine->RequestContext();
				ctx->Prepare(method);
				ctx->SetObject(behaviorObj);
				ctx->SetArgObject(0, obj);
				ctx->SetArgObject(1, bullet);
				ctx->SetArgObject(2, player);
				ctx->SetArgDWord(3, (asDWORD)force);
				bool handled = false;
				std::int32_t r = ctx->Execute();
				if (r == asEXECUTION_FINISHED) {
					handled = (ctx->GetReturnByte() != 0);
				} else if (r == asEXECUTION_EXCEPTION) {
					LOGE("An exception \"{}\" occurred in \"{}\"", ctx->GetExceptionString(), ctx->GetExceptionFunction()->GetDeclaration());
				}
				engine->ReturnContext(ctx);
				behaviorObj->Release();
				if (handled) {
					return true;
				}
			}
		}
		asIScriptFunction* hook = GetMainModule()->GetFunctionByDecl("void onObjectHit(jjOBJ@, jjOBJ@, jjPLAYER@, int)");
		if (hook == nullptr) {
			return false;
		}
		asIScriptContext* ctx = engine->RequestContext();
		ctx->Prepare(hook);
		ctx->SetArgObject(0, obj);
		ctx->SetArgObject(1, bullet);
		ctx->SetArgObject(2, player);
		ctx->SetArgDWord(3, (asDWORD)force);
		if (ctx->Execute() == asEXECUTION_EXCEPTION) {
			LOGE("An exception \"{}\" occurred in \"{}\"", ctx->GetExceptionString(), ctx->GetExceptionFunction()->GetDeclaration());
		}
		engine->ReturnContext(ctx);
		return true;
	}

	void LevelScriptLoader::GrantPickupEffect(std::uint8_t eventId, Actors::Player* player)
	{
		// What a pickup does besides its points (so far: food; drinks are 0xA3-0xA5, Pepsi, Coke and milk)
		if (_eventConverter == nullptr) {
			_eventConverter = std::make_unique<Compatibility::EventConverter>();
		}
		auto result = _eventConverter->TryConvert(nullptr, (Compatibility::JJ2Event)eventId, 0);
		if (result.Type == EventType::Food) {
			player->ConsumeFood(eventId >= 0xA3 && eventId <= 0xA5);
		}
	}

	std::int32_t LevelScriptLoader::GetObjectHitForce(Actors::Player* p, const Legacy::jjOBJ* target)
	{
		// jjPLAYER::getObjectHitForce(): 1 buttstomping or in a sugar rush, -1 in a special move of a character
		// that canHurt, -101 running fast into a frozen object, else 0
		if (p->_sugarRushLeft > 0.0f || p->_currentSpecialMove == Actors::Player::SpecialMoveType::Buttstomp) {
			return 1;
		}
		std::int32_t slot = (std::int32_t)p->_playerType - (std::int32_t)PlayerType::Jazz;
		if (p->_currentSpecialMove != Actors::Player::SpecialMoveType::None && slot >= 0 && slot < 3 && _characters[slot].canHurt) {
			return -1;
		}
		if (target != nullptr && target->freeze > 0 && p->_speed.Length() >= 9.0f) {
			return -101;
		}
		return 0;
	}

	bool LevelScriptLoader::OnPlayerTouch(Actors::Player* player, Actors::ActorBase* other)
	{
		// JJ2 handles a player touching a SPECIAL or PICKUP object as objectHit() does, which is the script's
		// (see TouchScriptObjects(), once a tick); ENEMY objects keep the engine's own handling
		auto* wrapper = runtime_cast<Legacy::ScriptLegacyObject>(other);
		if (wrapper == nullptr) {
			return false;
		}
		std::uint32_t handling = wrapper->GetObject()->_playerHandling;
		return (handling == HandlingSpecial || handling == HandlingPickup);
	}

	void LevelScriptLoader::TickScriptObjects()
	{
		// Every script object once, by number; one made on the way (a higher number) runs in this tick as well
		for (std::int32_t id = 1; id < jjObjectCount; id++) {
			auto it = _scriptObjects.find(id);
			if (it == _scriptObjects.end()) {
				continue;
			}
			auto actor = it->second.lock();
			auto* wrapper = runtime_cast<Legacy::ScriptLegacyObject>(actor.get());
			if (wrapper == nullptr) {
				auto native = _nativeObjects.find(id);
				if (native != _nativeObjects.end() && actor != nullptr && !actor->GetState(Actors::ActorState::IsDestroyed)) {
					StepFloatingPickup(native->second);
				}
				continue;
			}
			if (wrapper->GetState(Actors::ActorState::IsDestroyed)) {
				continue;
			}
			wrapper->Tick();
		}
	}

	void LevelScriptLoader::StepFloatingPickup(NativeObject& native)
	{
		// 1.24's Obj_Pickup: the tick after it is knocked loose it turns FLOAT; from then on Obj_fn_4018c0 (16.16):
		// the floor below its bottom ahead stops it, otherwise it slows by 1/8 a tick; it moves, and falls by the
		// gravity (a quarter of it under the water); landing it bounces back up at half the speed, until that is
		// below 1/4. The frame turns every 4 ticks
		auto actor = native.Actor.lock();
		if (actor == nullptr) {
			return;
		}
		Legacy::jjOBJ* obj = native.Object;
		if (native.Float == 0) {
			// (still: one given a speed earlier in this tick, by an object before it, turns FLOAT now)
			auto* collectible = runtime_cast<Actors::Collectibles::CollectibleBase>(actor.get());
			if (collectible != nullptr && collectible->IsUntouched() && (obj->xSpeed != 0.0f || obj->ySpeed != 0.0f)) {
				collectible->LetScriptMove();
				native.Float = 2;
				obj->state = 20;
			}
			return;
		}
		if (native.Float == 1) {
			native.Float = 2;
			obj->state = 20;
			return;
		}
		auto fx = [](float v) { return (std::int32_t)std::lround((double)v * 65536.0); };
		AnimTable& table = GetAnimTable();
		const Legacy::jjANIMFRAME* frame = (obj->curFrame != 0 ? table.GetFrame(obj->curFrame) : nullptr);
		std::int32_t hotX = (frame != nullptr ? frame->hotSpotX : 0);
		std::int32_t bottom = ((frame != nullptr ? frame->height + frame->hotSpotY : 0) + 2) * 0x10000;
		std::int32_t x = fx(obj->xPos), y = fx(obj->yPos), xs = fx(obj->xSpeed), ys = fx(obj->ySpeed), ya = fx(obj->yAcc);
		auto* tileMap = _levelHandler->TileMap();
		auto masked = [tileMap](std::int32_t px, std::int32_t py) {
			if (tileMap == nullptr) {
				return false;
			}
			Tiles::TileCollisionParams params = { Tiles::TileDestructType::None, false };
			return !tileMap->IsTileEmpty(AABBf((float)(px >> 16), (float)(py >> 16), (float)(px >> 16), (float)(py >> 16)), params);
		};
		if (masked(x + xs, bottom + y)) {
			xs = 0;
		} else if (xs < -0x2000) {
			xs += 0x2000;
		} else if (xs > 0x2000) {
			xs -= 0x2000;
		} else {
			xs = 0;
		}
		x += xs;
		y += ys;
		ys += ya;
		if (!masked(x + hotX * 0x10000, bottom + y)) {
			constexpr std::int32_t Gravity = 0x2000;
			ya = ((float)(y >> 16) > _levelHandler->_waterLevel ? Gravity / 4 : Gravity);
		} else {
			std::int32_t half = ys / 2;
			ys = -half;
			if (std::abs(half) < 0x4000) {
				ys = 0;
			} else {
				y += ys;
			}
		}
		if ((GetGameTicks() & 3) == 0) {
			const Legacy::jjANIMATION* anim = table.GetAnim((std::uint32_t)obj->curAnim);
			obj->frameID++;
			if (anim == nullptr || obj->frameID >= (std::int32_t)anim->frameCount) {
				obj->frameID = 0;
			}
			obj->curFrame = table.GetCurFrame((std::uint32_t)obj->curAnim, (std::uint32_t)obj->frameID);
		}
		obj->xPos = (float)x / 65536.0f;
		obj->yPos = (float)y / 65536.0f;
		obj->xSpeed = (float)xs / 65536.0f;
		obj->ySpeed = (float)ys / 65536.0f;
		obj->yAcc = (float)ya / 65536.0f;
		actor->MoveInstantly(Vector2f(obj->xPos, obj->yPos), Actors::MoveType::Absolute | Actors::MoveType::Force);
		native.Pos = actor->_pos;
		native.Speed = Vector2f(obj->xSpeed, obj->ySpeed);
	}

	void LevelScriptLoader::TouchScriptObjects()
	{
		// Every tick, in object order: each player touching a SPECIAL or PICKUP script object hits it
		if (_scriptObjects.empty()) {
			return;
		}
		// (a native object the script gave a behavior this tick is the script's already, as in JJ2)
		HandOverNativeObjects();
		SmallVector<std::int32_t, 0> ids;
		for (auto& [id, weak] : _scriptObjects) {
			if (!weak.expired()) {
				ids.push_back(id);
			}
		}
		std::sort(ids.begin(), ids.end());
		for (std::int32_t id : ids) {
			auto actor = _scriptObjects[id].lock();
			auto* wrapper = runtime_cast<Legacy::ScriptLegacyObject>(actor.get());
			if (wrapper == nullptr || wrapper->GetState(Actors::ActorState::IsDestroyed)) {
				continue;
			}
			Legacy::jjOBJ* obj = wrapper->GetObject();
			// (one the script made this tick has no hitbox before its first update yet; JJ2 touches it at once)
			wrapper->UpdateAABB();
			for (auto* player : _levelHandler->_players) {
				// (a hook may change the handling, or a pickup be collected, while it is touched)
				std::uint32_t handling = obj->_playerHandling;
				if ((handling != HandlingSpecial && handling != HandlingPickup) || !player->IsCollidingWith(wrapper)) {
					continue;
				}
				bool scripted = obj->_scriptedCollisions;
				if (ObjectHitByPlayer(obj, GetPlayerBackingStore(player), GetObjectHitForce(player, obj), handling) &&
					handling == HandlingPickup && !scripted) {
					// A pickup touched is collected once (jjPLAYER::objectHit() itself leaves the handling as it is)
					obj->_playerHandling = 4;	// HANDLING::EXPLOSION
				}
			}
		}
	}

	bool LevelScriptLoader::ShotHitsObject(Actors::Weapons::ShotBase* shot, Actors::ActorBase* target)
	{
		// A player's shot reaching a script object, as JJ2+ 6.6d handles it (measured; isTarget plays no part):
		// IGNOREBULLET lets it pass, and so do PICKUP and other objects; DESTROYBULLET ends it without harm; a
		// SPECIAL object of scripted collisions takes it as jjOBJ::objectHit() does (the damage, then onObjectHit
		// with the shot, which flies on); ENEMY and other SPECIAL objects are the engine's (the damage, and the shot
		// ends). Returns false to leave it to the engine.
		auto* wrapper = runtime_cast<Legacy::ScriptLegacyObject>(target);
		if (wrapper == nullptr) {
			return false;
		}
		Legacy::jjOBJ* obj = wrapper->GetObject();
		std::uint32_t handling = obj->_playerHandling;
		bool alive = (obj->energy > 0 && obj->state != Legacy::sKILL);
		if (!alive || (handling != HandlingEnemy && handling != HandlingSpecial) || obj->_bulletHandling == BulletIgnore) {
			return true;
		}
		if (obj->_bulletHandling == BulletDestroy) {
			if (shot->GetHealth() > 0) {
				shot->DecreaseHealth(INT32_MAX);
			}
			return true;
		}
		if (handling != HandlingSpecial || !obj->_scriptedCollisions) {
			// Extended: ice freezes a freezable object for 200 ticks (powered up 254) as jjOBJ::objectHit() does,
			// the engine's own path left it out; the shot ends as on any enemy
			if (shot->GetWeaponType() == WeaponType::Freezer && obj->_freezable && obj->_bulletHandling == BulletHurt) {
				if (obj->state != Legacy::sFREEZE) {
					obj->oldState = obj->state;
				}
				obj->state = Legacy::sFREEZE;
				obj->freeze = (shot->IsPoweredUp() ? 254 : 200);
			}
			return false;
		}
		if (shot->GetHealth() <= 0) {
			return true;
		}
		PullNativeObjects();
		Legacy::jjOBJ* bullet = NativeShotObject(shot);
		if (bullet == nullptr) {
			return false;
		}
		ObjectHitByBullet(bullet, obj, handling);
		// The hit or the hook leaving the shot exploding ends it (a shot the hook deleted is removed already)
		bool ends = (bullet->state == Legacy::sEXPLODE);
		PushNativeObjects();
		if (ends && shot->GetHealth() > 0) {
			shot->DecreaseHealth(INT32_MAX);
		}
		return true;
	}

	Legacy::jjOBJ* LevelScriptLoader::GetObjectByID(std::int32_t id)
	{
		if (auto* wrapper = runtime_cast<Legacy::ScriptLegacyObject>(GetScriptObject(id))) {
			return wrapper->GetObject();
		}
		return GetNativeObject(id);
	}

	// BEHAVIOR:: ids of JJ2's player bullets
	static bool IsBulletBehavior(std::uint32_t behavior)
	{
		switch (behavior) {
			case 4288304:	// BULLET
			case 4289712:	// ICEBULLETPU
			case 4291504:	// BOUNCERBULLET
			case 4292320:	// BOUNCERBULLETPU
			case 4293904:	// RFBULLET
			case 4294992:	// TOASTERBULLET
			case 4297648:	// SEEKERBULLET
			case 4299568:	// PEPPERBULLET
			case 4299952:	// ELECTROBULLET
			case 4296832:	// TNT (Extended: emulated as well, RunTnt())
			case 4205904:	// EXPLOSION (Extended: emulated as well, RunExplosion())
			case 4199984:	// EXPLOSION2
				return true;
			default:
				return false;
		}
	}

	// Extended: `jjOBJ::pathMovement()` as JJ2+ 6.6d's plus.dll (0x100941d0, measured in st155), in 16.16. Entering a
	// tile (var[6] keeps it as y << 16 | x) reads its event: 15/16 push left/right by the signed 8 bits of the parameter
	// (xAcc), 20 lifts by 2 (yAcc), and 242 (a path) sets the angle (var[7], 1024 a turn; turned on by it if
	// relative), at random turned round (bit 10), the speed (6 bits, a quarter pixel each, along the truncated
	// sine table), snaps the other axis to the tile's line and waits 70 ticks per step; any other event stops
	// the pushes. Waiting counts down; else the speeds and pushes move it (no walls). Online JJ2+ draws the random
	// turn from the object's own seed; here it's the game's random numbers
	void LevelScriptLoader::PathMovement(Legacy::jjOBJ* obj)
	{
		auto fx = [](float v) { return (std::int32_t)std::lround((double)v * 65536.0); };
		auto fl = [](std::int32_t v) { return (float)v / 65536.0f; };
		auto sine = [](std::int32_t a) { return (std::int32_t)(std::sin((a & 1023) * 6.283185307179586 / 1024.0) * 65536.0); };
		std::int32_t x = fx(obj->xPos), y = fx(obj->yPos);
		std::int32_t tx = x / 0x200000, ty = y / 0x200000;
		std::int32_t xa = fx(obj->xAcc), ya = fx(obj->yAcc);
		if (ty * 0x10000 + tx != obj->get_var(6)) {
			obj->set_var(6, ty * 0x10000 + tx);
			std::uint32_t ev = _levelHandler->EventMap()->GetOriginalEvent((std::uint16_t)tx, (std::uint16_t)ty);
			auto param = [ev](std::int32_t offset, std::int32_t length) {
				std::int32_t bits = std::abs(length);
				std::uint32_t v = (ev >> (offset + 12)) & ((1u << bits) - 1);
				return (std::int32_t)(length < 0 && (v & (1u << (bits - 1))) != 0 ? v | ~((1u << bits) - 1) : v);
			};
			bool lift = false;
			switch (ev & 0xFF) {
				case 15: xa = -param(0, -8) * 0x10000; break;
				case 16: xa = param(0, -8) * 0x10000; break;
				case 20: xa = 0; ya = -0x20000; lift = true; break;
				case 242: {
					std::int32_t angle = (param(9, 1) != 0 ? (obj->get_var(7) + param(6, 3) * 0x80) & 0x3FF : param(6, 3) << 7);
					if (param(10, 1) != 0 && (RandWord32() & 1) != 0) {
						angle += 0x200;
					}
					obj->set_var(7, angle);
					std::int32_t xs = param(0, 6) * sine(angle + 0x100) / 4;
					obj->xSpeed = fl(xs);
					if (xs != 0) {
						y = ty * 0x200000 + 0xC0000;
						obj->direction = (xs > 0 ? 0 : -1);
					}
					std::int32_t ys = param(0, 6) * sine(angle) / 4;
					obj->ySpeed = fl(ys);
					if (ys != 0) {
						x = tx * 0x200000 + 0xA0000;
					}
					obj->counter = param(11, 3) * 70;
					xa = 0;
					break;
				}
				default: xa = 0; break;
			}
			if (!lift) {
				ya = 0;
			}
			obj->xAcc = fl(xa);
			obj->yAcc = fl(ya);
		}
		if (obj->counter != 0) {
			obj->counter--;
		} else {
			x += xa + fx(obj->xSpeed);
			y += ya + fx(obj->ySpeed);
		}
		obj->xPos = fl(x);
		obj->yPos = fl(y);
	}

	// Extended: JJ2's TOASTERBULLET (1.24's Obj_fn_418960 and Obj_fn_418740), measured in JJ2+ 6.6d (st140, st141),
	// in 16.16. Starting, it takes its creator's direction (and speed, added); the other way it drifts at random by
	// -1/64..2/64 a tick. It slows by 1/64 a tick (6 at most); its frames turn every 8 ticks and it is gone after
	// the last; into a wall it is gone. var[0] is -4. Not emulated: its bubbles under water (it's gone instead),
	// following the player that fired it, the powered-up one's burst
	void LevelScriptLoader::RunToaster(Legacy::jjOBJ* obj)
	{
		auto fx = [](float v) { return (std::int32_t)std::lround((double)v * 65536.0); };
		auto fl = [](std::int32_t v) { return (float)v / 65536.0f; };
		AnimTable& anims = GetAnimTable();
		if (obj->yPos > _levelHandler->_waterLevel) {
			obj->deleteObject();
			return;
		}
		switch (obj->state) {
			case Legacy::sSTART: {
				obj->set_var(0, -0x40000);
				if (obj->_creatorType == 0) {		// CREATOR::OBJECT
					if (Legacy::jjOBJ* creator = GetObjectByID(obj->_creatorID)) {
						obj->direction = creator->direction;
						obj->xSpeed = fl(obj->direction * fx(obj->xSpeed) + fx(creator->xSpeed));
						obj->xAcc = fl(obj->direction * fx(obj->xAcc));
					} else if (obj->_creatorID == 0) {
						// (object 0, which a script names as no creator, faces right and stands still)
						obj->direction = 1;
						obj->xAcc = 0.0f;
					}
				}
				std::int32_t drift = (std::int32_t)(RandWord32() & 3) * 0x400 - 0x400;
				if (obj->direction != 0) {
					obj->yAcc = fl(drift);
				} else {
					obj->xAcc = fl(drift);
				}
				obj->state = Legacy::sFLY;
				break;
			}
			case Legacy::sFLY:
			case 23: {		// (STATE::ACTION as well)
				std::int32_t x = fx(obj->xPos), y = fx(obj->yPos), xs = fx(obj->xSpeed), ys = fx(obj->ySpeed);
				std::int32_t xa = fx(obj->xAcc), ya = fx(obj->yAcc);
				auto slow = [](std::int32_t v) { return (v > 0x400 ? v - 0x400 : (v < -0x400 ? v + 0x400 : 0)); };
				if (obj->direction != 0) {
					xs = (xs > 0x60000 ? 0x60000 : (xs < -0x60000 ? -0x60000 : slow(xs)));
					x += obj->get_var(7) + xs;
					ys += ya;
					y += ys;
				} else {
					ys = slow(ys);
					y += ys;
					xs += xa;
					x += xs;
				}
				obj->xPos = fl(x); obj->yPos = fl(y); obj->xSpeed = fl(xs); obj->ySpeed = fl(ys);
				bool wall = false;
				if (auto* tileMap = _levelHandler->TileMap()) {
					float px = (float)(x >> 16), py = (float)(y >> 16);
					Tiles::TileCollisionParams params = { Tiles::TileDestructType::None, false };
					wall = !tileMap->IsTileEmpty(AABBf(px, py, px, py), params);
				}
				Legacy::jjANIMATION* anim = anims.GetAnim(obj->curAnim);
				if (!wall) {
					if ((obj->counter & 7) == 0) {
						obj->frameID++;
					}
					if (anim == nullptr || obj->frameID >= (std::int32_t)anim->frameCount) {
						obj->deleteObject();
						return;
					}
				} else {
					if (obj->counter == 0) {
						obj->counter = 3;
					}
					obj->xSpeed = obj->xAcc = obj->ySpeed = obj->yAcc = 0.0f;
					obj->state = Legacy::sEXPLODE;
					obj->counter = 4;
				}
				if (anim != nullptr && anim->frameCount > 0) {
					obj->curFrame = anim->FirstFrame + (std::uint32_t)(obj->frameID % anim->frameCount);
				}
				obj->counter++;
				break;
			}
			case Legacy::sKILL:
			case 4:
			case Legacy::sEXPLODE:
				obj->deleteObject();
				break;
			default:
				break;
		}
	}

	// Extended: JJ2's TNT (1.24's Obj_TntArmedExplosiveNoPickup, 0x419090), measured in JJ2+ 6.6d (st144, st146, st149).
	// Armed (any state but EXPLODE) it counts up and turns EXPLODE past counterEnd, or every 4th tick when an object
	// that triggersTNT (a jjOBJ, or one of the engine's enemies) is less than 64 px away each way; the counter starts
	// again then. Exploding, it counts on and blasts at 20: the players as jjOBJ::blast() does, and the objects within
	// sqrt(0x2400) = 96 px (BlastObjects(), with TNT's own rules); 16 ticks later it is gone. Not emulated: the
	// explosion object it leaves, its sounds, players setting it off in the multiplayer modes
	void LevelScriptLoader::RunExplosion(Legacy::jjOBJ* obj, bool second)
	{
		// Extended: JJ2's BEHAVIOR::EXPLOSION and EXPLOSION2, measured in JJ2+ 6.6d (st175/st176). EXPLOSION: the
		// counter goes up, the frame every 4 of it, and the object goes after its animation's last frame. EXPLOSION2
		// first takes the kill animation (the frame stays) and HANDLING::EXPLOSION, then the frame goes on every 8
		// game ticks
		if (second) {
			if (obj->_playerHandling != 4) {		// HANDLING::EXPLOSION
				obj->_playerHandling = 4;
				if (obj->killAnim != 0) {
					obj->curAnim = obj->killAnim;
				}
			} else if ((_gameTicks & 7) == 0) {
				obj->frameID++;
			}
		} else {
			obj->counter++;
			if ((obj->counter & 3) == 0) {
				obj->frameID++;
			}
		}
		Legacy::jjANIMATION* anim = (obj->curAnim != 0 ? GetAnimTable().GetAnim(obj->curAnim) : nullptr);
		std::int32_t frameCount = (anim != nullptr ? (std::int32_t)anim->frameCount : 1);
		if (obj->frameID >= frameCount) {
			obj->deleteObject();
			return;
		}
		if (anim != nullptr) {
			obj->curFrame = anim->FirstFrame + (std::uint32_t)obj->frameID;
		}
	}

	void LevelScriptLoader::RunTnt(Legacy::jjOBJ* obj)
	{
		AnimTable& anims = GetAnimTable();
		Legacy::jjANIMATION* anim = anims.GetAnim(obj->curAnim);
		auto nextFrame = [obj, anim]() {
			obj->frameID++;
			if (anim == nullptr || obj->frameID >= (std::int32_t)anim->frameCount) {
				obj->frameID = 0;
			}
		};
		auto frame = [obj, anim](std::int32_t n) {
			if (anim != nullptr && anim->frameCount > 0) {
				obj->curFrame = anim->FirstFrame + (std::uint32_t)(n % anim->frameCount);
			}
		};
		if (obj->state != Legacy::sEXPLODE) {
			obj->state = 1;		// STATE::DELAYEDSTART
			obj->counter++;
			if (obj->counter > (std::int32_t)obj->counterEnd) {
				obj->counter = 0;
				obj->state = Legacy::sEXPLODE;
			} else if ((obj->counter & 3) == 0) {
				nextFrame();
				auto near = [obj](float x, float y) {
					std::int32_t dx = (std::int32_t)(obj->xPos - x), dy = (std::int32_t)(obj->yPos - y);
					return dx > -64 && dx < 64 && dy > -64 && dy < 64;
				};
				bool triggered = false;
				for (std::int32_t id = 1; id < jjObjectCount && !triggered; id++) {
					Legacy::jjOBJ* other = GetObjectByID(id);
					if (other == nullptr || other == obj || !other->_triggersTNT) {
						continue;
					}
					if (auto* w = runtime_cast<Legacy::ScriptLegacyObject>(GetScriptObject(id))) {
						if (w->GetState(Actors::ActorState::IsDestroyed)) {
							continue;
						}
					}
					triggered = near(other->xPos, other->yPos);
				}
				if (!triggered) {
					// (the engine's own: not script objects, nor those a script holds a jjOBJ of, tested above)
					for (auto& a : _levelHandler->_actors) {
						auto* enemy = runtime_cast<Actors::Enemies::EnemyBase>(a.get());
						if (enemy == nullptr || runtime_cast<Legacy::ScriptLegacyObject>(a.get()) != nullptr ||
							enemy->GetState(Actors::ActorState::IsDestroyed) || enemy->GetHealth() <= 0 || !near(a->_pos.X, a->_pos.Y)) {
							continue;
						}
						bool held = false;
						for (auto& pair : _nativeObjects) {
							if (pair.second.Actor.lock().get() == a.get()) {
								held = true;
								break;
							}
						}
						if (!held) {
							triggered = true;
							break;
						}
					}
				}
				if (triggered) {
					obj->counter = 0;
					obj->state = Legacy::sEXPLODE;
				}
			}
			frame(obj->frameID);
			return;
		}
		obj->counter++;
		if ((obj->counter & 3) == 3) {
			nextFrame();
		}
		if (obj->counter < 20) {
			frame(0);
			return;
		}
		if (obj->objType != 4) {
			obj->objType = 4;
			obj->_blastable = false;
			BlastPlayers(obj->xPos, obj->yPos, (float)0x2400, obj);
			BlastObjects(obj, 0x2400);
		}
		if (obj->counter >= 36) {
			obj->deleteObject();
		}
	}

	// Extended: JJ2's BOUNCERBULLET (Jazz2.exe 1.24 at 0x417BB0, the address the id is), in its 16.16 fixed point:
	// it falls (a quarter as fast under water), and bounces off the mask at 7/8 of its speed; the 17th bounce or
	// counterEnd explodes it. var[0] counts the bounces, var[7] is a push along x that fades by 1/8 px a tick.
	// Not emulated: its bounce sound
	void LevelScriptLoader::RunBouncer(Legacy::jjOBJ* obj, bool pu)
	{
		auto fx = [](float v) { return (std::int32_t)std::lround((double)v * 65536.0); };
		auto fl = [](std::int32_t v) { return (float)v / 65536.0f; };
		auto masked = [this](std::int32_t x, std::int32_t y) {
			auto* tileMap = _levelHandler->TileMap();
			if (tileMap == nullptr) {
				return false;
			}
			float px = (float)(x >> 16), py = (float)(y >> 16);
			Tiles::TileCollisionParams params = { Tiles::TileDestructType::None, false };
			return !tileMap->IsTileEmpty(AABBf(px, py, px, py), params);
		};
		auto seven8 = [](std::int32_t v) { return (std::int32_t)(((std::int64_t)v * -7) / 8); };
		auto nine8 = [](std::int32_t v) { return (std::int32_t)(((std::int64_t)v * -9) / 8); };
		// BOUNCERBULLETPU (0x417EF0): caps of 6, bounces at 9/8 (off a ceiling at a random 9/8 to 16/8), doesn't step
		// back off the floor, turns its acceleration on one wall bounce in four and lasts 32 bounces. Its random numbers
		// are jjRandom()'s here, not JJ2's own

		if (obj->state == Legacy::sSTART) {
			if (obj->_creatorType == 0) {		// CREATOR::OBJECT
				if (Legacy::jjOBJ* creator = GetObjectByID(obj->_creatorID)) {
					obj->direction = creator->direction;
					obj->xSpeed = fl(obj->direction * fx(obj->xSpeed) + fx(creator->xSpeed));
					obj->xAcc = fl(obj->direction * fx(obj->xAcc));
				}
			}
			obj->state = Legacy::sBOUNCE;
		} else if (obj->state == Legacy::sKILL || obj->state == Legacy::sDEACTIVATE) {
			obj->deleteObject();
			return;
		}

		std::int32_t x = fx(obj->xPos), y = fx(obj->yPos), xs = fx(obj->xSpeed), ys = fx(obj->ySpeed);
		std::int32_t push = obj->get_var(7);
		x += push + xs;
		std::int32_t oldYs = ys;
		y += ys;
		obj->set_var(7, push > 0x2000 ? push - 0x2000 : (push < -0x2000 ? push + 0x2000 : 0));
		xs += fx(obj->xAcc);
		const std::int32_t gravity = 0x2000;
		ys = oldYs + fx(obj->yAcc) + (y > fx(_levelHandler->GetWaterLevel()) ? gravity / 4 : gravity);
		if ((std::int32_t)obj->counterEnd < obj->counter) {
			obj->state = Legacy::sEXPLODE;
			obj->frameID = 0;
			obj->counter = 0;
		}
		xs = std::clamp(xs, pu ? -0x60000 : -0x80000, pu ? 0x60000 : 0x80000);
		ys = std::clamp(ys, pu ? -0x60000 : -0x40000, pu ? 0x60000 : 0x40000);

		bool up = masked(x, y - 0x40000), down = masked(x, y + 0x40000);
		bool left = masked(x - 0x20000, y), right = masked(x + 0x20000, y);
		std::int32_t bounced = 0;
		if (ys < 0 && up) {
			obj->set_var(0, obj->get_var(0) + 1);
			bounced = 1;
			if (pu) {
				std::int64_t v = (std::int64_t)((RandWord32() & 7) + 9) * ys;
				ys = (std::int32_t)-(v / 8);
			} else {
				ys = seven8(ys);
			}
		} else if (ys > 0 && down) {
			obj->set_var(0, obj->get_var(0) + 1);
			if (!pu) {
				y -= ys;
			}
			ys = (pu ? nine8(ys) : seven8(ys));
			bounced = 1;
		}
		if ((xs < 0 && left) || (xs > 0 && right)) {
			obj->set_var(0, obj->get_var(0) + 1);
			if (pu) {
				xs = nine8(xs);
				if ((RandWord32() & 3) == 0) {
					obj->xAcc = -obj->xAcc;
				}
			} else {
				xs = seven8(xs);
				obj->xAcc = -obj->xAcc;
			}
			bounced++;
		}
		obj->xPos = fl(x); obj->yPos = fl(y); obj->xSpeed = fl(xs); obj->ySpeed = fl(ys);
		if (obj->get_var(0) > (pu ? 32 : 16)) {
			obj->state = Legacy::sEXPLODE;
			obj->frameID = 0;
			obj->counter = -1;
		}
		obj->counter++;
		if ((obj->counter & 3) == 0) {
			obj->frameID++;
			if (Legacy::jjANIMATION* anim = GetAnimTable().GetAnim(obj->curAnim)) {
				if ((std::uint32_t)obj->frameID >= anim->frameCount) {
					obj->frameID = 0;
				}
				obj->curFrame = anim->FirstFrame + (std::uint32_t)obj->frameID;
			}
		}
		(void)bounced;
	}

	bool LevelScriptLoader::RunNativeBehavior(Legacy::jjOBJ* obj, std::uint32_t behavior)
	{
		// Extended: JJ2's BEHAVIOR::BULLET as measured in JJ2+ 6.6d; the other bullets of the players fly as it
		// does (their own turns, bounces and trails aren't emulated). Nothing is hurt by it: a bullet of an object
		// passes through players even as ENEMYBULLET, and hits on objects are the engine's own shots' business
		if (!IsBulletBehavior(behavior)) {
			return false;
		}
		if ((behavior == 4291504 || behavior == 4292320) && obj->state != Legacy::sEXPLODE) {
			RunBouncer(obj, behavior == 4292320);
			return true;
		}
		if (behavior == 4294992) {
			RunToaster(obj);
			return true;
		}
		if (behavior == 4296832) {
			RunTnt(obj);
			return true;
		}
		if (behavior == 4205904 || behavior == 4199984) {
			RunExplosion(obj, behavior == 4199984);
			return true;
		}
		AnimTable& anims = GetAnimTable();
		switch (obj->state) {
			case Legacy::sSTART: {
				// The bullet of an object takes its creator's direction now, and turns its speed by it once more
				if (obj->_creatorType == 0) {		// CREATOR::OBJECT
					if (Legacy::jjOBJ* creator = GetObjectByID(obj->_creatorID)) {
						// (+ 0.0f: JJ2's fixed point has no negative zero)
						obj->direction = creator->direction;
						obj->xSpeed = obj->xSpeed * obj->direction + 0.0f;
						obj->xAcc = obj->xAcc * obj->direction + 0.0f;
					}
				}
				obj->state = Legacy::sFLY;
				[[fallthrough]];
			}
			case Legacy::sFLY: {
				// Out of time or into a wall: it explodes where it is
				bool wall = false;
				if (auto* tileMap = _levelHandler->TileMap()) {
					// (jjMaskedPixel() where it is; no script runs here to find the level by)
					float nx = (float)(std::int32_t)obj->xPos, ny = (float)(std::int32_t)obj->yPos;
					Tiles::TileCollisionParams params = { Tiles::TileDestructType::None, false };
					wall = !tileMap->IsTileEmpty(AABBf(nx, ny, nx, ny), params);
				}
				if (obj->counter > obj->counterEnd || wall) {
					obj->state = Legacy::sEXPLODE;
					obj->counter = 1;
					break;
				}
				obj->xPos += obj->xSpeed;
				obj->yPos += obj->ySpeed;
				obj->xSpeed = std::clamp(obj->xSpeed + obj->xAcc, -10.0f, 10.0f);
				obj->ySpeed = std::clamp(obj->ySpeed + obj->yAcc, -10.0f, 10.0f);
				obj->counter++;
				if ((obj->counter & 3) == 0) {
					if (Legacy::jjANIMATION* anim = anims.GetAnim(obj->curAnim)) {
						if (anim->frameCount > 0) {
							obj->curFrame = anim->FirstFrame + (std::uint32_t)((obj->counter / 4) % anim->frameCount);
						}
					}
				}
				break;
			}
			case Legacy::sEXPLODE: {
				// The tick after, the explosion's animation; its frames go on every 8 game ticks, then it's gone
				if (obj->curAnim != obj->killAnim) {
					Legacy::jjANIMATION* anim = (obj->killAnim != 0 ? anims.GetAnim(obj->killAnim) : nullptr);
					if (anim == nullptr || anim->frameCount == 0) {
						obj->deleteObject();
						break;
					}
					obj->curAnim = obj->killAnim;
					obj->curFrame = anim->FirstFrame;
					obj->_playerHandling = 4;		// HANDLING::EXPLOSION
				} else if ((_gameTicks % 8) == 0) {
					Legacy::jjANIMATION* anim = anims.GetAnim(obj->curAnim);
					if (anim == nullptr || obj->curFrame + 1 >= anim->FirstFrame + anim->frameCount) {
						obj->deleteObject();
					} else {
						obj->curFrame++;
						obj->frameID++;
					}
				}
				break;
			}
			default:
				break;
		}
		return true;
	}

	// Extended: jjTILE, the tile map's animated tiles as JJ2+ sees them (measured in 6.6d, st46). JJ2 keeps an animation's
	// frames expanded: a ping-pong one goes forwards, holds the last frame pingPongWait times, goes back from the last
	// frame and holds the first frame wait times; a plain one holds its last frame wait times. The random wait isn't in it.
	// The fps is JJ2's (the level converter stores 50 / fps as the frame duration).
	bool LevelScriptLoader::IsValidTile(std::uint16_t id)
	{
		auto* tileMap = _levelHandler->TileMap();
		if (tileMap == nullptr) {
			return false;
		}
		if ((id & 0x8000) != 0) {
			return (id & 0x7FFF) < (std::uint16_t)tileMap->_animatedTiles.size();
		}
		return id < 0x1000;
	}

	std::uint8_t LevelScriptLoader::GetTileFps(std::uint16_t id)
	{
		if (!IsValidTile(id) || (id & 0x8000) == 0) {
			return 0;
		}
		float duration = _levelHandler->TileMap()->_animatedTiles[id & 0x7FFF].FrameDuration;
		return (duration > 0.0f ? (std::uint8_t)std::min(std::lround(50.0f / duration), 255L) : 0);
	}

	void LevelScriptLoader::SetTileFps(std::uint16_t id, std::uint8_t fps)
	{
		if (!IsValidTile(id) || (id & 0x8000) == 0) {
			return;
		}
		// (as the converter makes it: in sixteenths)
		_levelHandler->TileMap()->_animatedTiles[id & 0x7FFF].FrameDuration = (fps == 0 ? 0.0f : (float)(16 * 50 / fps) / 16.0f);
	}

	void LevelScriptLoader::GetTileFrames(std::uint16_t id, SmallVector<std::uint16_t, 0>& frames)
	{
		frames.clear();
		if (!IsValidTile(id)) {
			return;
		}
		if ((id & 0x8000) == 0) {
			frames.push_back(id);
			return;
		}
		auto* tileMap = _levelHandler->TileMap();
		auto& anim = tileMap->_animatedTiles[id & 0x7FFF];
		// (a frame that is itself an animated tile is named as JJ2 names it)
		auto name = [tileMap](std::uint16_t t) -> std::uint16_t {
			return (t >= tileMap->_animatedTilesOffset ? (std::uint16_t)(0x8000 | (t - tileMap->_animatedTilesOffset)) : t);
		};
		std::int32_t n = (std::int32_t)anim.Tiles.size();
		if (n == 0) {
			return;
		}
		for (auto& f : anim.Tiles) {
			frames.push_back(name(f.TileID));
		}
		if (anim.IsPingPong) {
			for (std::int32_t i = 0; i < anim.PingPongDelay; i++) {
				frames.push_back(name(anim.Tiles[n - 1].TileID));
			}
			for (std::int32_t i = n - 1; i >= 0; i--) {
				frames.push_back(name(anim.Tiles[i].TileID));
			}
			for (std::int32_t i = 0; i < anim.Delay; i++) {
				frames.push_back(name(anim.Tiles[0].TileID));
			}
		} else {
			for (std::int32_t i = 0; i < anim.Delay; i++) {
				frames.push_back(name(anim.Tiles[n - 1].TileID));
			}
		}
	}

	bool LevelScriptLoader::SetTileFrames(std::uint16_t id, const SmallVector<std::uint16_t, 0>& frames, bool pingPong, std::uint16_t wait, std::uint16_t randomWait, std::uint16_t pingPongWait)
	{
		if (frames.empty() || !IsValidTile(id) || (id & 0x8000) == 0) {
			return false;
		}
		auto& anim = _levelHandler->TileMap()->_animatedTiles[id & 0x7FFF];
		anim.Tiles.clear();
		for (std::uint16_t f : frames) {
			// (a frame that is itself an animated tile names it as the level does)
			anim.Tiles.push_back({ (std::uint16_t)((f & 0x8000) != 0 ? _levelHandler->TileMap()->_animatedTilesOffset + (f & 0x7FFF) : (f & 0x0FFF)) });
		}
		anim.IsPingPong = pingPong;
		anim.Delay = (std::int16_t)wait;
		anim.DelayJitter = (std::int16_t)randomWait;
		anim.PingPongDelay = pingPongWait;
		anim.CurrentTileIdx = 0;
		anim.Forwards = true;
		anim.FramesLeft = anim.FrameDuration;
		return true;
	}

	std::int32_t LevelScriptLoader::AddBulletObject(std::uint8_t eventId, float x, float y, std::uint16_t creatorID, std::uint32_t creatorType)
	{
		if (!IsBulletBehavior(ObjectPresets[eventId].Behavior)) {
			return -1;
		}
		std::int32_t id = AddScriptControlledObject(eventId, x, y, nullptr);
		Legacy::jjOBJ* bullet = GetObjectByID(id);
		if (bullet == nullptr) {
			return 0;
		}
		if (Legacy::jjOBJ* preset = _presets[eventId]) {
			bullet->CopyPresetFrom(preset);
		}
		bullet->_creatorID = creatorID;
		bullet->_creatorType = creatorType;
		// (an explosion keeps the preset's state, st175)
		if ((std::uint32_t)bullet->behavior != 4205904 && (std::uint32_t)bullet->behavior != 4199984) {
			bullet->state = Legacy::sSTART;
		}
		RunNativeBehavior(bullet, (std::uint32_t)bullet->behavior);
		return id;
	}

	std::int32_t LevelScriptLoader::FireObjectBullet(Legacy::jjOBJ* obj, std::uint8_t eventId)
	{
		// JJ2+ jjOBJ::fireBullet(), measured in 6.6d: the object of the event at the gun spot of the shooter's frame
		// (mirrored the other way round than drawn), made by the shooter (CREATOR::OBJECT) and facing its way, with
		// the preset's speed and acceleration turned to that; it starts in STATE::START on the next behavior run
		float x = obj->xPos, y = obj->yPos;
		if (Legacy::jjANIMFRAME* frame = (obj->curFrame != 0 ? GetAnimTable().GetFrame(obj->curFrame) : nullptr)) {
			std::int32_t dx = frame->gunSpotX - frame->hotSpotX;
			x += (float)(obj->direction < 0 ? dx : -dx);
			y -= (float)(frame->gunSpotY - frame->hotSpotY);
		}
		std::int32_t id;
		Legacy::jjOBJ* preset = _presets[eventId];
		asIScriptFunction* presetFunc = (preset != nullptr ? (asIScriptFunction*)preset->behavior : nullptr);
		asIScriptObject* presetObject = (preset != nullptr ? (asIScriptObject*)preset->behavior : nullptr);
		if (presetFunc != nullptr || presetObject != nullptr || !IsBulletBehavior(ObjectPresets[eventId].Behavior)) {
			id = Legacy::jjOBJ::jjAddObject(eventId, x, y, (std::uint16_t)obj->objectID, 0, (std::uint32_t)-1);
		} else {
			// A bullet: a script object that flies by the emulated behavior
			id = AddScriptControlledObject(eventId, x, y, nullptr);
			if (preset != nullptr) {
				if (Legacy::jjOBJ* bullet = GetObjectByID(id)) {
					bullet->CopyPresetFrom(preset);
				}
			}
		}
		Legacy::jjOBJ* bullet = GetObjectByID(id);
		if (bullet == nullptr) {
			return 0;
		}
		bullet->_creatorID = (std::uint16_t)obj->objectID;
		bullet->_creatorType = 0;		// CREATOR::OBJECT
		bullet->direction = obj->direction;
		if (IsBulletBehavior((std::uint32_t)bullet->behavior)) {
			bullet->xSpeed = bullet->xSpeed * obj->direction + 0.0f;
			bullet->xAcc = bullet->xAcc * obj->direction + 0.0f;
			bullet->state = Legacy::sSTART;
		}
		return id;
	}

	template<typename T>
	static std::shared_ptr<Actors::Weapons::ShotBase> SpawnScriptShot(ILevelHandler* levelHandler, const std::shared_ptr<Actors::ActorBase>& owner,
		Vector3i initialPos, Vector2f gunspotPos, Vector2f speed, float angle, bool isFacingLeft, std::uint8_t upgrades)
	{
		std::shared_ptr<T> shot = std::make_shared<T>();
		std::uint8_t shotParams[1] = { upgrades };
		shot->OnActivated(Actors::ActorActivationDetails(levelHandler, initialPos, shotParams));
		shot->OnFire(owner, gunspotPos, speed, angle, isFacingLeft);
		levelHandler->AddActor(shot);
		return shot;
	}

	std::int32_t LevelScriptLoader::FirePlayerBullet(Actors::Player* player, std::uint8_t gun, bool depleteAmmo, bool requireAmmo, std::uint32_t direction, const float* angle)
	{
		// JJ2+ jjPLAYER::fireBullet(): one bullet of the gun (0 = the current one) from the player, measured in
		// JJ2+ 6.6d: the blaster costs nothing, other guns one shot, and with none left nothing is fired unless
		// requireAmmo is false. RIGHT/LEFT/UP aim that way; an angle is in radians from straight up, clockwise.
		// Extended: Resurrection's own shot of the gun flies (no TNT: it isn't a bullet here); scripts get the
		// jjOBJ of JJ2's bullet for it
		if (gun > 9) {
			return 0;
		}
		WeaponType weapon = (gun == 0 ? player->_currentWeapon : (WeaponType)(gun - 1));
		std::int32_t w = (std::int32_t)weapon;
		if (weapon == WeaponType::TNT || w >= (std::int32_t)WeaponType::Thunderbolt) {
			return 0;
		}
		auto& ammo = player->_inventory.WeaponAmmo[w];
		bool free = (weapon == WeaponType::Blaster || ammo == Actors::Player::AmmoUnlimited);
		if (requireAmmo && !free && ammo < 256) {
			return 0;
		}

		bool isFacingLeft = player->IsFacingLeft();
		float shotAngle = 0.0f;
		bool up = false;
		if (angle != nullptr) {
			// JJ2's (sin a, -cos a) as Resurrection's facing and angle (down is positive)
			isFacingLeft = (std::sin(*angle) < 0.0f);
			shotAngle = (isFacingLeft ? *angle + fRadAngle90 : *angle - fRadAngle90);
		} else if (direction == Legacy::dirRIGHT) {
			isFacingLeft = false;
		} else if (direction == Legacy::dirLEFT) {
			isFacingLeft = true;
		} else if (direction == Legacy::dirUP) {
			shotAngle = (isFacingLeft ? fRadAngle90 : fRadAngle270);
			up = true;
		}

		// The gun spot of the player's sprite, as GetFirePointAndAngle() takes it (without changing the animation)
		Vector3i initialPos((std::int32_t)player->_pos.X, (std::int32_t)player->_pos.Y, player->_renderer.layer() - 2);
		Vector2f gunspotPos = player->_pos;
		if (player->_currentAnimation != nullptr && player->_currentAnimation->Base != nullptr) {
			auto* base = player->_currentAnimation->Base;
			gunspotPos.X += (base->Hotspot.X - base->Gunspot.X) * (isFacingLeft ? 1 : -1);
			gunspotPos.Y -= (base->Hotspot.Y - base->Gunspot.Y);
		}
		if (up) {
			initialPos.X = (std::int32_t)gunspotPos.X;
		} else {
			initialPos.Y = (std::int32_t)gunspotPos.Y;
		}

		std::shared_ptr<Actors::ActorBase> owner = player->shared_from_this();
		std::uint8_t upgrades = player->_inventory.WeaponUpgrades[w];
		Vector2f speed = player->_speed;
		std::shared_ptr<Actors::Weapons::ShotBase> shot;
		switch (weapon) {
			case WeaponType::Blaster: shot = SpawnScriptShot<Actors::Weapons::BlasterShot>(_levelHandler, owner, initialPos, gunspotPos, speed, shotAngle, isFacingLeft, upgrades); break;
			case WeaponType::Bouncer: shot = SpawnScriptShot<Actors::Weapons::BouncerShot>(_levelHandler, owner, initialPos, gunspotPos, speed, shotAngle, isFacingLeft, upgrades); break;
			case WeaponType::Freezer: shot = SpawnScriptShot<Actors::Weapons::FreezerShot>(_levelHandler, owner, initialPos, gunspotPos, speed, shotAngle, isFacingLeft, upgrades); break;
			case WeaponType::Seeker: shot = SpawnScriptShot<Actors::Weapons::SeekerShot>(_levelHandler, owner, initialPos, gunspotPos, speed, shotAngle, isFacingLeft, upgrades); break;
			case WeaponType::RF: shot = SpawnScriptShot<Actors::Weapons::RFShot>(_levelHandler, owner, initialPos, gunspotPos, speed, shotAngle, isFacingLeft, upgrades); break;
			case WeaponType::Toaster: shot = SpawnScriptShot<Actors::Weapons::ToasterShot>(_levelHandler, owner, initialPos, gunspotPos, speed, shotAngle, isFacingLeft, upgrades); break;
			case WeaponType::Pepper: shot = SpawnScriptShot<Actors::Weapons::PepperShot>(_levelHandler, owner, initialPos, gunspotPos, speed, shotAngle, isFacingLeft, upgrades); break;
			case WeaponType::Electro: shot = SpawnScriptShot<Actors::Weapons::ElectroShot>(_levelHandler, owner, initialPos, gunspotPos, speed, shotAngle, isFacingLeft, upgrades); break;
			default: return 0;
		}

		if (depleteAmmo && !free) {
			ammo -= std::min(ammo, (std::uint32_t)256);
		}

		Legacy::jjOBJ* obj = NativeShotObject(shot.get());
		if (obj == nullptr) {
			return 0;
		}
		obj->state = Legacy::sSTART;
		obj->direction = (isFacingLeft ? -1 : 1);
		// The preset's acceleration points the bullet's way; an upward bullet lives two thirds as long
		float acc = obj->xAcc;
		if (angle != nullptr) {
			obj->xAcc = acc * std::sin(*angle);
			obj->yAcc = -acc * std::cos(*angle);
		} else if (up) {
			obj->xAcc = 0.0f;
			obj->yAcc = -acc;
			obj->counterEnd = (std::uint8_t)(obj->counterEnd * 2 / 3);
		} else if (isFacingLeft) {
			obj->xAcc = -acc;
		}
		return obj->objectID;
	}

	Legacy::jjOBJ* LevelScriptLoader::NativeShotObject(Actors::Weapons::ShotBase* shot)
	{
		// The jjOBJ of a player's shot (made the first time a script needs it): JJ2's bullet object for its weapon
		for (auto& [id, native] : _nativeObjects) {
			if (native.Actor.lock().get() == shot) {
				return native.Object;
			}
		}
		std::shared_ptr<Actors::ActorBase> actor = shot->shared_from_this();
		std::int32_t id = RegisterScriptObject(actor);
		if (id <= 0) {
			return nullptr;
		}
		// OBJECT::BLASTERBULLET..TOASTERBULLET are 1..6, FIREBALLBULLET 7, ELECTROBULLET 8; powered up 8 more
		std::uint8_t eventId;
		switch (shot->GetWeaponType()) {
			case WeaponType::Blaster: eventId = 1; break;
			case WeaponType::Bouncer: eventId = 2; break;
			case WeaponType::Freezer: eventId = 3; break;
			case WeaponType::Seeker: eventId = 4; break;
			case WeaponType::RF: eventId = 5; break;
			case WeaponType::Toaster: eventId = 6; break;
			case WeaponType::Pepper: eventId = 7; break;
			case WeaponType::Electro: eventId = 8; break;
			default: eventId = 0; break;
		}
		if (eventId != 0 && shot->IsPoweredUp()) {
			eventId += 8;
		}
		void* mem = asAllocMem(sizeof(Legacy::jjOBJ));
		auto* obj = new(mem) Legacy::jjOBJ();
		obj->objectID = (std::int16_t)id;
		ApplyPreset(obj, eventId);
		obj->_nativeActive = true;
		Vector2f pos = shot->GetPos();
		obj->xOrg = pos.X;
		obj->yOrg = pos.Y;
		Actors::Player* owner = shot->GetOwner();
		obj->set_creatorType(CreatorPlayer);
		obj->set_creatorID((std::uint16_t)(owner != nullptr ? owner->GetPlayerIndex() : 0));
		obj->state = Legacy::sFLY;
		obj->animSpeed = shot->GetStrength();
		auto& native = _nativeObjects[id];
		if (native.Object != nullptr) {
			native.Object->_nativeActive = false;
			native.Object->Release();
		}
		native.Object = obj;
		native.Actor = actor;
		KeepSlotObject(id, obj);
		PullNativeObject(native);
		return obj;
	}

	bool LevelScriptLoader::ObjectHitByPlayer(Legacy::jjOBJ* target, Legacy::jjPLAYER* player, std::int32_t force, std::uint32_t handling)
	{
		if (handling != HandlingEnemy && handling != HandlingSpecial && handling != HandlingPickup) {
			return false;
		}
		Actors::Player* p = player->_player;
		// The hooks take over SPECIAL and PICKUP objects of scripted collisions; the call itself then says false
		if (target->_scriptedCollisions && handling != HandlingEnemy) {
			CallObjectHitHook(target, nullptr, player, force);
			return false;
		}
		Actors::ActorBase* actor = GetNativeActor(target);
		if (handling == HandlingPickup) {
			// Only what is a pickup by its event is collected
			if (ObjectPresets[target->eventID].PlayerHandling != HandlingPickup) {
				return false;
			}
			if (actor != nullptr) {
				actor->OnHandleCollision(p);
				PullNativeObjects();
				return true;
			}
			player->set_score(player->get_score() + target->points);
			GrantPickupEffect(target->eventID, p);
			target->behavior = 4199984u;	// BEHAVIOR::EXPLOSION2
			return true;
		}
		if (force == 0) {
			return false;
		}
		if (handling == HandlingSpecial) {
			// What a SPECIAL object does is its own (crates break); the engine's actors take the attack as damage
			if (actor == nullptr) {
				return false;
			}
			actor->DecreaseHealth(4, p);
			PullNativeObjects();
			return true;
		}
		if (actor != nullptr) {
			actor->DecreaseHealth(4, p);
			PullNativeObjects();
		} else {
			if (target->state == sKILL || target->energy <= 0) {
				return false;
			}
			std::int32_t energy = target->energy - 4;
			if (energy <= 0) {
				target->energy = 0;
				target->state = sKILL;
				player->set_score(player->get_score() + target->points);
			} else {
				target->energy = (std::int8_t)energy;
				target->justHit = 5;
			}
		}
		// The player bounces off what they attacked (a buttstomp or sugar rush, or a frozen object run into)
		if (force == 1) {
			player->set_invincibility(-70);
			player->set_ySpeed(-8.0f);
		} else if (force == -101) {
			player->set_invincibility(-10);
			player->set_ySpeed(-6.0f);
		}
		return true;
	}

	// Extended: 1.24's ObjectTakeDamage() turns a crate it hurts into one that breaks (state ACTION, IGNOREBULLET), whatever
	// behavior it has (st78, st79: a script's carrot crate)
	static void CrateTakesHit(Legacy::jjOBJ* obj)
	{
		switch (obj->eventID) {
			case 46: case 47: case 48: case 52: case 62: case 70:	// the crates
				// (one the hit killed stays killed; unmeasured)
				if (obj->state != Legacy::sKILL) {
					obj->state = Legacy::sACTION;
				}
				obj->set_bulletHandling(1);	// HANDLING::IGNOREBULLET
				break;
			default:
				break;
		}
	}

	void LevelScriptLoader::ObjectHitByBullet(Legacy::jjOBJ* bullet, Legacy::jjOBJ* target, std::uint32_t handling)
	{
		if (handling != HandlingEnemy && handling != HandlingSpecial) {
			return;
		}
		Legacy::jjPLAYER* player = nullptr;
		Actors::ActorBase* owner = nullptr;
		if (bullet->get_creatorType() == CreatorPlayer) {
			player = GetPlayerBackingStore((std::int32_t)bullet->get_creatorID());
			auto players = GetPlayers();
			if (bullet->get_creatorID() < players.size()) {
				owner = players[bullet->get_creatorID()];
			}
		}
		// A bullet with a freeze (ICEBULLET 200, ICEBULLETPU 254, or any a script gave one) freezes for that many ticks
		// and does no damage, as 1.24 tests it (st137)
		std::uint8_t freezeTicks = bullet->freeze;
		bool ice = (freezeTicks > 0);
		bool scripted = (target->_scriptedCollisions && handling == HandlingSpecial && !ice);
		bool hurt = false;
		Actors::ActorBase* actor = GetNativeActor(target);
		if (actor != nullptr) {
			if (ice) {
				if (actor->GetState(Actors::ActorState::CanBeFrozen)) {
					actor->_frozenTimeLeft = (float)freezeTicks * FrameTimer::FramesPerSecond / 70.0f;
				}
			} else {
				actor->DecreaseHealth(bullet->animSpeed, owner);
				hurt = true;
			}
			PullNativeObjects();
			// (killed, it reads KILL at once as in JJ2)
			if (hurt && target->energy <= 0) {
				target->state = sKILL;
			}
		} else if (target->state != sKILL && target->_bulletHandling != BulletIgnore) {
			if (target->_bulletHandling == BulletHurt && target->energy > 0) {
				if (ice) {
					if (target->_freezable) {
						if (target->state != sFREEZE) {
							target->oldState = target->state;
						}
						target->state = sFREEZE;
						target->freeze = freezeTicks;
					}
				} else {
					target->freeze = 0;
					std::int32_t energy = target->energy - bullet->animSpeed;
					target->justHit = 5;
					hurt = true;
					if (energy <= 0) {
						target->energy = 0;
						target->state = sKILL;
						if (player != nullptr) {
							player->set_score(player->get_score() + target->points);
						}
					} else {
						target->energy = (std::int8_t)energy;
					}
				}
			}
		}
		if (scripted) {
			// The hook decides what becomes of the bullet
			if (hurt) {
				CrateTakesHit(target);
			}
			CallObjectHitHook(target, bullet, player, bullet->animSpeed);
			return;
		}
		if (target->_bulletHandling != BulletIgnore && ((bullet->get_var(6) & 16) == 0 || target->_bulletHandling == BulletDestroy) && !target->_ricochetProp) {
			bullet->state = sEXPLODE;
		}
		if (hurt) {
			CrateTakesHit(target);
		}
	}

	// Extended: a bullet's hits (Jazz2.exe 1.24: ObjectsUpdatePass(), 0x4282E0 and ObjectTakeDamage()). Every tick, as
	// the objects run in their order, a flying object of HANDLING::PLAYERBULLET (whoever made it) tests the objects
	// before its behavior moves it: the first ENEMY or SPECIAL one in number order its frame touches (one common
	// pixel is enough in JJ2+ 6.6d, st75/st76, where 1.24 wanted more than 7; a laser, var[6] & 4, everything less than 16 px above or below ahead of it, and it goes on) takes
	// the hit. One that causesRicochet throws it back first (unless var[6] & 6: then one without var[6] & 4 is gone);
	// var[9] counts the throws, and once thrown it is only thrown again when var[10] > 7. A dying target stops it
	// unharmed. Then the hit, as ObjectHitByBullet(). The engine's own enemies have no jjOBJ: one the bullet's box
	// touches, if no object was hit, takes the bullet's animSpeed as damage and the bullet explodes unless it pierces
	// (var[6] & 16); they don't throw bullets back. Returns false if the bullet is gone
	// The barrels: GEMBARREL, CARROTBARREL, ONEUPBARREL, BOMBCRATE... as 1.24's ObjectTakeDamage() lists them
	static bool IsBarrelEvent(std::uint8_t eventId)
	{
		return (eventId == 49 || eventId == 50 || eventId == 51 || eventId == 69 || eventId == 95);
	}

	// A barrel broken by a laser or TNT: the engine's own breaks (its contents come out); one a script runs turns ACTION.
	// The points go to the player who fired
	void LevelScriptLoader::BreakBarrel(Legacy::jjOBJ* by, Legacy::jjOBJ* barrel)
	{
		Actors::ActorBase* owner = nullptr;
		if (by != nullptr && by->get_creatorType() == CreatorPlayer) {
			auto players = GetPlayers();
			if (by->get_creatorID() < players.size()) {
				owner = players[by->get_creatorID()];
			}
			if (Legacy::jjPLAYER* p = GetPlayerBackingStore((std::int32_t)by->get_creatorID())) {
				p->set_score(p->get_score() + barrel->points);
			}
		}
		if (Actors::ActorBase* actor = GetNativeActor(barrel)) {
			actor->DecreaseHealth(INT32_MAX, owner);
			PullNativeObjects();
			barrel->state = Legacy::sKILL;
			return;
		}
		barrel->state = Legacy::sACTION;
	}

	bool LevelScriptLoader::BulletHitsObjects(Legacy::ScriptLegacyObject* wrapper)
	{
		constexpr std::uint32_t HandlingPlayerBullet = 1;
		Legacy::jjOBJ* bullet = wrapper->GetObject();
		if (bullet->_playerHandling != HandlingPlayerBullet || bullet->state == Legacy::sSTART || bullet->state == Legacy::sEXPLODE) {
			return true;
		}
		AnimTable& table = GetAnimTable();
		const bool laser = (bullet->get_var(6) & 4) != 0;
		bool hitAny = false;
		bool laserEnds = false;
		for (std::int32_t id = 1; id < jjObjectCount; id++) {
			if (id == bullet->objectID) {
				continue;
			}
			Legacy::jjOBJ* obj = GetObjectByID(id);
			if (obj == nullptr) {
				continue;
			}
			if (auto* w = runtime_cast<Legacy::ScriptLegacyObject>(GetScriptObject(id))) {
				if (w->GetState(Actors::ActorState::IsDestroyed)) {
					continue;
				}
			}
			std::uint32_t handling = obj->_playerHandling;
			if (handling != HandlingEnemy && handling != HandlingSpecial && handling != HandlingPickup) {
				continue;
			}
			bool touches;
			if (laser) {
				touches = (bullet->direction < 0 ? obj->xPos <= bullet->xPos : bullet->xPos <= obj->xPos) &&
					std::abs((std::int32_t)std::lround((double)(bullet->yPos - obj->yPos) * 65536.0)) < 0x100000;
			} else {
				const Legacy::jjANIMFRAME* frame = (bullet->curFrame != 0 ? table.GetFrame(bullet->curFrame) : nullptr);
				touches = (frame != nullptr && obj->curFrame != 0 && frame->doesCollide((std::int32_t)bullet->xPos, (std::int32_t)bullet->yPos, bullet->direction,
					(obj->curFrame != 0 ? table.GetFrame(obj->curFrame) : nullptr), (std::int32_t)obj->xPos, (std::int32_t)obj->yPos, obj->direction, true));
			}
			if (!touches) {
				continue;
			}
			if (handling == HandlingPickup) {
				// 1.24 (Obj_fn_4282e0): a still pickup gets half the bullet's speed (16.16, rounded to zero) and its
				// direction; the bullet goes on (st139)
				if (obj->xSpeed == 0.0f && obj->ySpeed == 0.0f) {
					auto fx = [](float v) { return (std::int32_t)std::lround((double)v * 65536.0); };
					obj->xSpeed = (float)(fx(bullet->xSpeed) / 2) / 65536.0f;
					obj->ySpeed = (float)(fx(bullet->ySpeed) / 2) / 65536.0f;
					obj->direction = bullet->direction;
				}
				continue;
			}
			hitAny = true;
			// 16.16 as JJ2: back by its speed, turned round, a new vertical speed from the random
			auto ricochet = [bullet]() {
				auto fx = [](float v) { return (std::int32_t)std::lround((double)v * 65536.0); };
				std::int32_t xs = fx(bullet->xSpeed);
				bullet->xPos = (float)(fx(bullet->xPos) - xs) / 65536.0f;
				bullet->xSpeed = (float)-xs / 65536.0f;
				bullet->xAcc = -bullet->xAcc + 0.0f;
				bullet->direction = (std::int8_t)-bullet->direction;
				std::int32_t ys = (std::int32_t)(((RandWord32() & 0x7FFF) - 0x3FFF) * 0x10) - fx(bullet->ySpeed);
				bullet->ySpeed = (float)std::clamp(ys, -0x80000, 0x80000) / 65536.0f;
				bullet->set_var(10, 0);
				bullet->set_var(9, bullet->get_var(9) + 1);
			};
			if (obj->state != Legacy::sKILL && IsBarrelEvent(obj->eventID)) {
				// 1.24's ObjectTakeDamage() for the barrels (st147, st148): a laser breaks them (all in its line, then
				// it ends), a fire bullet ends on them, others are thrown back (one thrown lately ends instead)
				std::int32_t kind = bullet->get_var(6);
				if ((kind & 4) != 0) {
					BreakBarrel(bullet, obj);
					laserEnds = true;
					continue;
				}
				if ((kind & 2) != 0 || (bullet->get_var(9) != 0 && bullet->get_var(10) < 8)) {
					bullet->state = Legacy::sEXPLODE;
				} else {
					ricochet();
				}
				return true;
			}
			if (obj->state != Legacy::sKILL) {
				if (obj->_ricochetProp) {
					if ((bullet->get_var(6) & 6) == 0) {
						if (bullet->get_var(9) == 0 || bullet->get_var(10) > 7) {
							ricochet();
						}
					} else if ((bullet->get_var(6) & 4) == 0) {
						wrapper->Remove();
						return false;
					}
				}
				ObjectHitByBullet(bullet, obj, handling);
				if (bullet->_wrapper == nullptr || wrapper->GetState(Actors::ActorState::IsDestroyed)) {
					return false;
				}
			}
			if (!laser) {
				return true;
			}
		}
		if (laserEnds) {
			bullet->state = Legacy::sEXPLODE;
		}
		if (hitAny || bullet->state == Legacy::sEXPLODE) {
			return true;
		}
		wrapper->UpdateAABB();
		Actors::Enemies::EnemyBase* found = nullptr;
		_levelHandler->FindCollisionActorsByAABB(wrapper, wrapper->AABBInner, [this, &found](Actors::ActorBase* other) {
			if (runtime_cast<Legacy::ScriptLegacyObject>(other) != nullptr || other->GetState(Actors::ActorState::IsDestroyed)) {
				return true;
			}
			auto* enemy = runtime_cast<Actors::Enemies::EnemyBase>(other);
			if (enemy == nullptr || !enemy->CanCollideWithShots || enemy->GetState(Actors::ActorState::IsInvulnerable) || enemy->GetHealth() <= 0) {
				return true;
			}
			// (one a script holds a jjOBJ of was tested above)
			for (auto& pair : _nativeObjects) {
				if (pair.second.Actor.lock().get() == other) {
					return true;
				}
			}
			found = enemy;
			return false;
		});
		if (found != nullptr) {
			Actors::ActorBase* owner = nullptr;
			if (bullet->get_creatorType() == CreatorPlayer) {
				auto players = GetPlayers();
				if (bullet->get_creatorID() < players.size()) {
					owner = players[bullet->get_creatorID()];
				}
			}
			found->DecreaseHealth(bullet->animSpeed, owner);
			if ((bullet->get_var(6) & 16) == 0) {
				bullet->state = Legacy::sEXPLODE;
			}
		}
		return true;
	}

	// Extended: jjOBJ::blast(maxDistance, true)'s objects, measured in JJ2+ 6.6d (st77, st78; 1.24's TNT, 0x42E0B0):
	// every object (the blaster too) less than sqrt(|maxDistance|) whole pixels away that isBlastable. One of
	// HANDLING::PICKUP is thrown away at half the distance a tick, up to 6 each way; one of HURTBYBULLET with energy
	// loses ((|maxDistance| - d*d) * 8) / |maxDistance| + 1 of it (the others are left alone; 1.24's own reactions of
	// some kinds aren't copied). The engine's own enemies, which have no jjOBJ, take the same damage by where they are
	void LevelScriptLoader::BlastObjects(Legacy::jjOBJ* src, std::int32_t maxDistance)
	{
		const std::int64_t r = std::abs((std::int64_t)maxDistance);
		if (r == 0) {
			return;
		}
		auto fx = [](float v) { return (std::int32_t)std::lround((double)v * 65536.0); };
		const std::int32_t bx = fx(src->xPos), by = fx(src->yPos);
		auto inRange = [&](std::int32_t x, std::int32_t y, std::int64_t& d2) {
			std::int64_t dxp = (bx - x) / 65536, dyp = (by - y) / 65536;
			d2 = dxp * dxp + dyp * dyp;
			return d2 < r;
		};
		Legacy::jjPLAYER* player = nullptr;
		Actors::ActorBase* owner = nullptr;
		if (src->get_creatorType() == CreatorPlayer) {
			player = GetPlayerBackingStore((std::int32_t)src->get_creatorID());
			auto players = GetPlayers();
			if (src->get_creatorID() < players.size()) {
				owner = players[src->get_creatorID()];
			}
		}
		// TNT's own (1.24's Obj_fn_42e0b0, st146, st149): of other TNT only the nearest is set off (4 damage, its
		// counter from 0), and the barrels break
		const bool tnt = (src->eventID == 58);
		Legacy::jjOBJ* nearestTnt = nullptr;
		std::int64_t nearestD2 = r;
		for (std::int32_t id = 1; id < jjObjectCount; id++) {
			Legacy::jjOBJ* obj = GetObjectByID(id);
			if (obj == nullptr) {
				continue;
			}
			if (auto* w = runtime_cast<Legacy::ScriptLegacyObject>(GetScriptObject(id))) {
				if (w->GetState(Actors::ActorState::IsDestroyed)) {
					continue;
				}
			}
			std::int32_t x = fx(obj->xPos), y = fx(obj->yPos);
			std::int64_t d2;
			if (!inRange(x, y, d2) || !obj->_blastable) {
				continue;
			}
			if (tnt && obj->eventID == 58) {
				if (d2 < nearestD2) {
					nearestD2 = d2;
					nearestTnt = obj;
				}
				continue;
			}
			if (tnt && IsBarrelEvent(obj->eventID)) {
				if (obj->state != Legacy::sKILL) {
					BreakBarrel(src, obj);
				}
				continue;
			}
			if (obj->_playerHandling == HandlingPickup) {
				obj->xSpeed = (float)-std::clamp((bx - x) / 2, -0x60000, 0x60000) / 65536.0f + 0.0f;
				obj->ySpeed = (float)-std::clamp((by - y) / 2, -0x60000, 0x60000) / 65536.0f + 0.0f;
			}
			if (obj->_bulletHandling != BulletHurt || obj->state == Legacy::sKILL || obj->energy <= 0) {
				continue;
			}
			std::int32_t damage = (std::int32_t)(((r - d2) * 8) / r + 1);
			if (Actors::ActorBase* actor = GetNativeActor(obj)) {
				actor->DecreaseHealth(damage, owner);
				PullNativeObjects();
				// (killed, it reads KILL at once as in JJ2, st149)
				if (obj->energy <= 0) {
					obj->state = Legacy::sKILL;
				}
				CrateTakesHit(obj);
				continue;
			}
			obj->freeze = 0;
			obj->justHit = 5;
			std::int32_t energy = obj->energy - damage;
			if (energy <= 0) {
				obj->energy = 0;
				obj->state = Legacy::sKILL;
				if (player != nullptr) {
					player->set_score(player->get_score() + obj->points);
				}
			} else {
				obj->energy = (std::int8_t)energy;
			}
			CrateTakesHit(obj);
		}
		if (nearestTnt != nullptr) {
			nearestTnt->energy = (std::int8_t)std::max(nearestTnt->energy - 4, 0);
			nearestTnt->state = Legacy::sEXPLODE;
			nearestTnt->counter = 0;
		}
		// (in the level's own order; a hit may add actors)
		SmallVector<std::shared_ptr<Actors::ActorBase>, 0> actors;
		for (auto& a : _levelHandler->_actors) {
			actors.push_back(a);
		}
		for (auto& other : actors) {
			if (runtime_cast<Legacy::ScriptLegacyObject>(other.get()) != nullptr || other->GetState(Actors::ActorState::IsDestroyed)) {
				continue;
			}
			auto* enemy = runtime_cast<Actors::Enemies::EnemyBase>(other.get());
			if (enemy == nullptr || !enemy->CanCollideWithShots || enemy->GetState(Actors::ActorState::IsInvulnerable) || enemy->GetHealth() <= 0) {
				continue;
			}
			bool held = false;
			for (auto& pair : _nativeObjects) {
				if (pair.second.Actor.lock().get() == other.get()) {
					held = true;
					break;
				}
			}
			std::int64_t d2;
			if (held || !inRange(fx(other->_pos.X), fx(other->_pos.Y), d2)) {
				continue;
			}
			enemy->DecreaseHealth((std::int32_t)(((r - d2) * 8) / r + 1), owner);
		}
	}

	Legacy::jjOBJ* LevelScriptLoader::GetPreset(std::uint8_t eventId)
	{
		if (_presets[eventId] == nullptr) {
			void* mem = asAllocMem(sizeof(Legacy::jjOBJ));
			_presets[eventId] = new(mem) Legacy::jjOBJ();
			ApplyPreset(_presets[eventId], eventId);
		}
		// A script may change any preset whenever it holds it, so which events are taken over is worked out anew
		_presetOverridesDirty = true;
		return _presets[eventId];
	}

	void LevelScriptLoader::RebuildPresetOverrides()
	{
		_presetOverridesDirty = false;
		_presetOverrides.clear();
		if (_eventConverter == nullptr) {
			_eventConverter = std::make_unique<Compatibility::EventConverter>();
		}
		for (std::int32_t id = 1; id < 256; id++) {
			Legacy::jjOBJ* preset = _presets[id];
			if (preset == nullptr) {
				continue;
			}
			asIScriptFunction* func = preset->behavior;
			asIScriptObject* obj = preset->behavior;
			if (func == nullptr && obj == nullptr) {
				continue;
			}
			// Events whose conversion needs the level being imported cannot be told apart at run time
			switch ((Compatibility::JJ2Event)id) {
				case Compatibility::JJ2Event::SAVE_POINT:
				case Compatibility::JJ2Event::SCENERY_DESTRUCT:
				case Compatibility::JJ2Event::AREA_EOL:
				case Compatibility::JJ2Event::AREA_EOL_WARP:
				case Compatibility::JJ2Event::AREA_SECRET_WARP:
				case Compatibility::JJ2Event::LIGHT_RESET:
				case Compatibility::JJ2Event::POWERUP_SWAP:
					continue;
				default:
					break;
			}
			auto result = _eventConverter->TryConvert(nullptr, (Compatibility::JJ2Event)id, 0);
			if (result.Type != EventType::Empty) {
				_presetOverrides[(std::uint16_t)result.Type] = (std::uint8_t)id;
			}
		}
	}

	std::shared_ptr<Actors::ActorBase> LevelScriptLoader::SpawnPresetOverride(EventType type, const Actors::ActorActivationDetails& details)
	{
		if (_presetOverridesDirty) {
			RebuildPresetOverrides();
		}
		auto it = _presetOverrides.find((std::uint16_t)type);
		if (it == _presetOverrides.end()) {
			return nullptr;
		}

		void* mem = asAllocMem(sizeof(Legacy::jjOBJ));
		auto* obj = new(mem) Legacy::jjOBJ();
		obj->CopyPresetFrom(_presets[it->second]);
		obj->eventID = it->second;
		obj->xPos = obj->xOrg = (float)details.Pos.X;
		obj->yPos = obj->yOrg = (float)details.Pos.Y;

		auto wrapper = std::make_shared<Legacy::ScriptLegacyObject>(this, obj);
		wrapper->OnActivated(details);
		obj->objectID = (std::int16_t)RegisterScriptObject(wrapper);
		KeepSlotObject(obj->objectID, obj);
		return wrapper;
	}

	void LevelScriptLoader::DrawWorldSprite(Resources::GenericGraphicResource* base, float x, float y, std::int32_t direction, float scaleX, float scaleY,
		std::int32_t layerZ, std::uint32_t mode, std::uint8_t param, std::int32_t angle)
	{
		auto* tileMap = _levelHandler->TileMap();
		if (tileMap == nullptr || base == nullptr || base->TextureDiffuse == nullptr || base->FrameCount <= 0) {
			return;
		}
		bool flipX = Legacy::IsFlippedX(direction), flipY = Legacy::IsFlippedY(direction);
		if (scaleX < 0.0f) { flipX = !flipX; scaleX = -scaleX; }
		if (scaleY < 0.0f) { flipY = !flipY; scaleY = -scaleY; }

		const Recti rect = base->GetFrameRect(0);
		if (rect.W <= 0 || rect.H <= 0) {
			return;
		}
		const Vector2i anchor = base->GetFrameAnchor(0, flipX, flipY);
		const Vector2i texSize = base->TextureDiffuse->GetSize();
		const float wFrac = (float)rect.W / texSize.X;
		const float hFrac = (float)rect.H / texSize.Y;

		Tiles::TileMap::DestructibleDebris d = {};
		// The quad's top-left is the given point minus the frame's anchor (its hotspot inside the drawn area)
		d.Pos = Vector2f(x + (rect.W * 0.5f - anchor.X) * scaleX, y + (rect.H * 0.5f - anchor.Y) * scaleY);
		d.Depth = tileMap->GetScriptDrawDepth(layerZ);
		d.Size = Vector2f(rect.W * scaleX, rect.H * scaleY);
		d.Scale = 1.0f;
		if ((angle & 1023) != 0) {
			// Extended: turned around the hotspot, 1024 a whole turn, counterclockwise on the screen as jjSin()/jjCos() go
			// (as the Rust port draws it); the quad turns around Pos, the frame's middle is FrameOffset from it
			d.FrameOffset = Vector2f(d.Pos.X - x, d.Pos.Y - y);
			d.Pos = Vector2f(x, y);
			d.Angle = -(float)(angle & 1023) * fTwoPi / 1024.0f;
		}
		d.Alpha = Legacy::SpriteModeToAlpha(mode, param);
		d.Time = 1.0f;
		d.TexScaleX = (flipX ? -wFrac : wFrac);
		d.TexBiasX = (float)rect.X / texSize.X + (flipX ? wFrac : 0.0f);
		d.TexScaleY = (flipY ? -hFrac : hFrac);
		d.TexBiasY = (float)rect.Y / texSize.Y + (flipY ? hFrac : 0.0f);
		d.DiffuseTexture = base->TextureDiffuse.get();
		d.PaletteOffset = GetSpritePaletteOffset(
			(base->Flags & GenericGraphicResourceFlags::Indexed) == GenericGraphicResourceFlags::Indexed, mode, param);
		// One-colour modes (the hit flash) show as a brightened sprite
		d.Flags = (mode == spriteType_SINGLECOLOR || mode == spriteType_BLENDLIGHTEN ? Tiles::TileMap::DebrisFlags::AdditiveBlending : Tiles::TileMap::DebrisFlags::None);
		tileMap->AddScriptSprite(d);
	}

	void playSample(float xPixel, float yPixel, std::int32_t sample, std::int32_t volume, std::int32_t frequency) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		owner->PlaySample(Vector2f(xPixel, yPixel), sample, volume, frequency, false, -1);
	}
	int32_t playLoopedSample(float xPixel, float yPixel, std::int32_t sample, std::int32_t channel, std::int32_t volume, std::int32_t frequency) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		owner->PlaySample(Vector2f(xPixel, yPixel), sample, volume, frequency, false, channel);
		return channel;
	}
	void playPrioritySample(std::int32_t sample) {
		// Priority samples play non-positionally (relative to the listener) at full volume
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		owner->PlaySample(Vector2f(0.0f, 0.0f), sample, 63, 0, true, -1);
	}
	bool isSampleLoaded(std::int32_t sample) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return owner->IsSampleLoaded(sample);
	}
	bool loadSample(std::int32_t sample, const String& filename) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return owner->LoadSample(sample, filename);
	}

	bool getUseLayer8Speeds() {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->_useLayer8Speeds;
	}
	bool setUseLayer8Speeds(bool value) {
		return (ScriptLoader::FromActiveContext<LevelScriptLoader>()->_useLayer8Speeds = value);
	}

	jjWEAPON* get_jjWEAPON(int index) {
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetWeapon(index);
	}

	jjCHARACTER* get_jjCHARACTER(int index) {
		std::int32_t slot;
		switch (index) {
			default: slot = 0; break;
			case mSPAZ: slot = 1; break;
			case mLORI: slot = 2; break;
			case mBIRD: slot = 3; break;
			case mFROG: slot = 4; break;
			case mCHUCK: slot = 5; break;
		}
		return ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetCharacter(slot);
	}

	std::int32_t GetEvent(std::uint16_t tx, std::uint16_t ty) {
		auto* owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return (std::int32_t)(owner->GetLevelHandler()->EventMap()->GetOriginalEvent(tx, ty) & 0xFF);
	}
	// A parameter is `length` bits (signed if negative) from bit `offset` on, which counts from bit 12 of the event;
	// everything out of the 32 bits is 0, as in JJ2+
	std::int32_t GetEventParamWrapper(std::uint16_t tx, std::uint16_t ty, std::int32_t offset, std::int32_t length) {
		auto* owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		std::int64_t first = (std::int64_t)offset + 12, bits = std::abs((std::int64_t)length);
		if (first < 0 || bits == 0 || first + bits > 32) {
			return 0;
		}
		std::uint32_t value = owner->GetLevelHandler()->EventMap()->GetOriginalEvent(tx, ty) >> first;
		if (bits < 32) {
			value &= (1u << bits) - 1;
			if (length < 0 && (value & (1u << (bits - 1))) != 0) {
				value |= ~((1u << bits) - 1);
			}
		}
		return (std::int32_t)value;
	}
	void SetEventByte(std::uint16_t tx, std::uint16_t ty, std::uint8_t newEventId) {
		auto* owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		owner->ChangeOriginalEvent(tx, ty, (owner->GetLevelHandler()->EventMap()->GetOriginalEvent(tx, ty) & ~0xFFu) | newEventId);
	}
	void SetEventParam(std::uint16_t tx, std::uint16_t ty, std::int8_t offset, std::int8_t length, std::int32_t newValue) {
		auto* owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		std::int32_t first = (std::int32_t)offset + 12, bits = std::abs((std::int32_t)length);
		if (first < 0 || bits == 0 || first + bits > 32) {
			return;
		}
		std::uint32_t mask = (bits < 32 ? (1u << bits) - 1 : ~0u) << first;
		owner->ChangeOriginalEvent(tx, ty, (owner->GetLevelHandler()->EventMap()->GetOriginalEvent(tx, ty) & ~mask) | (((std::uint32_t)newValue << first) & mask));
	}

	Compatibility::JJ2OriginalData* LevelScriptLoader::GetOriginalData() const
	{
		return _levelHandler->_originalData.get();
	}

	// Does the event of a tile over, as the import would have converted it
	void LevelScriptLoader::ChangeOriginalEvent(std::int32_t x, std::int32_t y, std::uint32_t value)
	{
		auto* events = _levelHandler->EventMap();
		auto* tiles = _levelHandler->TileMap();
		auto& data = _levelHandler->_originalData;
		Vector2i size = events->GetSize();
		if (data == nullptr || x >= size.X || y >= size.Y || events->GetOriginalEvent(x, y) == value) {
			return;
		}

		using namespace Compatibility;
		JJ2Level level;
		level.SetConversionContext(data->LevelName, data->Tileset, data->LightingStart, data->IsTsf);
		JJ2Event id = (JJ2Event)(std::uint8_t)value;
		std::uint32_t params = value >> 12;
		bool isGenerator = (id == JJ2Event::MODIFIER_GENERATOR);
		if (isGenerator) {
			id = (JJ2Event)(std::uint8_t)params;
		}
		if (_eventConverter == nullptr) {
			_eventConverter = std::make_unique<Compatibility::EventConverter>();
		}
		auto converted = _eventConverter->TryConvert(&level, id, params);
		Actors::ActorState flags = ((value & 0x400) != 0 ? Actors::ActorState::Illuminated : Actors::ActorState::None);

		tiles->ResetTileEventFlags(x, y);
		events->RemoveTargets(x, y);
		if (isGenerator && converted.Type != EventType::Empty) {
			events->AddGenerator(x, y, converted.Type, converted.Params, (std::uint8_t)(params >> 8), ((params >> 16) & 1) != 0, flags);
		} else {
			switch (converted.Type) {
				case EventType::LevelStart:
					events->StoreTileEvent(x, y, EventType::Empty);
					break;
				case EventType::WarpTarget:
					events->StoreTileEvent(x, y, EventType::Empty);
					events->AddWarpTarget(converted.Params[0], x, y);
					break;
				case EventType::ModifierOneWay:
				case EventType::ModifierVine:
				case EventType::ModifierHook:
				case EventType::SceneryDestruct:
				case EventType::SceneryDestructButtstomp:
				case EventType::TriggerArea:
				case EventType::SceneryDestructSpeed:
				case EventType::SceneryCollapse:
				case EventType::ModifierHPole:
				case EventType::ModifierVPole:
					events->StoreTileEvent(x, y, converted.Type, flags, converted.Params);
					tiles->SetTileEventFlags(x, y, converted.Type, converted.Params);
					break;
				default:
					events->StoreTileEvent(x, y, converted.Type, flags, converted.Params);
					break;
			}
		}
		events->SetOriginalEvent(x, y, value);
	}

	// 1 is translucent, 3 invisible, 4 the caption; the flipped tile is the same one
	std::uint8_t GetTileType(std::uint16_t tile) {
		auto* data = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetOriginalData();
		std::uint32_t id = tile & 0xFFF;
		return (data != nullptr && tile < 0x4000 && id < data->TileTypes.size() ? data->TileTypes[id] : 0);
	}
	std::uint8_t SetTileType(std::uint16_t tile, std::uint8_t value) {
		auto* owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto* data = owner->GetOriginalData();
		std::uint32_t id = tile & 0xFFF;
		if (data == nullptr || tile >= 0x4000 || GetTileType(tile) == value) {
			return value;
		}
		if (id >= data->TileTypes.size()) {
			data->TileTypes.resize(id + 1);
		}
		data->TileTypes[id] = value;
		owner->GetLevelHandler()->TileMap()->SetTileAlpha((std::int32_t)id, value == 1 ? 192 : (value == 3 ? 0 : 255));
		return value;
	}

	// TODO


	// Online-only (the server stage): until then the value real JJ2+ gives in Single Player (st180)
	bool LevelScriptLoader::jjSendPacket(const jjSTREAM& packet, std::int32_t toClientID, std::uint32_t toScriptModuleID) {
		noop(); return true;
	}

	// TODO

	std::uint16_t jjGetStaticTile(std::uint16_t tileID) {
		if ((tileID & 0x8000) == 0) {
			return tileID;
		}
		auto* tileMap = ScriptLoader::FromActiveContext<LevelScriptLoader>()->GetLevelHandler()->TileMap();
		std::int32_t frame = (tileMap != nullptr ? tileMap->GetAnimatedTileFrame(tileID & 0xFFF) : 0);
		return (std::uint16_t)((frame & 0xFFF) | (tileID & 0x3000));
	}
	std::uint16_t jjTileGet(std::uint8_t layer, std::int32_t xTile, std::int32_t yTile) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto tileMap = owner->GetLevelHandler()->TileMap();
		// Extended: `layer` is the JJ2 layer number (4 is the sprite layer), not the engine's layer index
		return (tileMap != nullptr ? tileMap->GetTile(ScriptLoader::FromActiveContext<LevelScriptLoader>()->MapScriptLayer(layer), xTile, yTile) : 0);
	}
	std::uint16_t jjTileSet(std::uint8_t layer, std::int32_t xTile, std::int32_t yTile, std::uint16_t newTile) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		auto tileMap = owner->GetLevelHandler()->TileMap();
		if (tileMap != nullptr && tileMap->SetTile(ScriptLoader::FromActiveContext<LevelScriptLoader>()->MapScriptLayer(layer), xTile, yTile, newTile)) {
			return newTile;
		}
		return 0;
	}
	void jjGenerateSettableTileArea(std::uint8_t layer, std::int32_t xTile, std::int32_t yTile, std::int32_t width, std::int32_t height) {
		// Every tile can be set in this engine
	}

	// TODO

	jjPLAYER* get_bottomFeeder() {
		return nullptr;		// Only in Roast Tag
	}
	jjPLAYER* get_tokenOwner() {
		return nullptr;
	}

	std::uint32_t jjCRC32(const jjSTREAM& input, std::uint32_t crc) {
		auto data = input.GetData();
		crc = ~crc;
		for (std::uint8_t b : data) {
			crc ^= b;
			for (std::int32_t i = 0; i < 8; i++) {
				crc = (crc >> 1) ^ ((crc & 1) != 0 ? 0xEDB88320u : 0u);
			}
		}
		return ~crc;
	}
	bool jjZlibCompress(const jjSTREAM& input, jjSTREAM& output) {
		auto data = input.GetData();
		uLongf size = compressBound((uLong)data.size());
		SmallVector<std::uint8_t, 0> buffer;
		buffer.resize_for_overwrite(size);
		if (compress(buffer.data(), &size, data.data(), (uLong)data.size()) != Z_OK) {
			return false;
		}
		output.SetData({ buffer.data(), (std::size_t)size });
		return true;
	}
	bool jjZlibUncompress(const jjSTREAM& input, jjSTREAM& output, std::uint32_t size) {
		auto data = input.GetData();
		if (size > 64 * 1024 * 1024) {
			return false;
		}
		SmallVector<std::uint8_t, 0> buffer;
		buffer.resize_for_overwrite((std::size_t)size + 1);
		// Less room than the data needs is no error, the rest is left out
		uLongf done = size;
		int r = uncompress(buffer.data(), &done, data.data(), (uLong)data.size());
		if (r != Z_OK && !(r == Z_BUF_ERROR && done == size)) {
			return false;
		}
		output.SetData({ buffer.data(), (std::size_t)done });
		return true;
	}

	template<typename T>
	static bool CloseTo(T a, T b, T epsilon) {
		if (a == b) {
			return true;
		}
		T diff = std::abs(a - b);
		if ((a == 0 || b == 0) && diff < epsilon) {
			return true;
		}
		return (diff / (std::abs(a) + std::abs(b)) < epsilon);
	}
	bool closeToFloat(float a, float b, float epsilon) {
		return CloseTo(a, b, epsilon);
	}
	bool closeToDouble(double a, double b, double epsilon) {
		return CloseTo(a, b, epsilon);
	}

	void setSpriteModeMapping(std::uint8_t index, const CScriptArray& indexMapping, const jjPAL& rgbMapping) {
		auto& mapping = ScriptLoader::FromActiveContext<LevelScriptLoader>()->spriteModeMappings[index];
		if (indexMapping.GetSize() < 256) {
			return;
		}
		if (mapping == nullptr) {
			mapping = std::make_unique<LevelScriptLoader::SpriteModeMapping>();
		}
		std::memcpy(mapping->Index, indexMapping.At(0), 256);
		mapping->Colors = rgbMapping;
		mapping->Used = true;
	}
	void setSpriteModeMappingDynamic(std::uint8_t index, const CScriptArray& indexMapping) {
		if (indexMapping.GetSize() < 256) {
			return;
		}
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		jjPAL colors;
		for (std::int32_t i = 0; i < 256; i++) {
			jjPALCOLOR color = owner->GetScriptPalette().getConstColor(*(const std::uint8_t*)indexMapping.At(i));
			colors.setColorEntry((std::uint8_t)i, color);
		}
		setSpriteModeMapping(index, indexMapping, colors);
	}
	bool isSpriteModeMappingUsed(std::uint8_t index) {
		return (ScriptLoader::FromActiveContext<LevelScriptLoader>()->spriteModeMappings[index] != nullptr);
	}
	std::int32_t firstFreeSpriteModeMapping() {
		for (std::int32_t i = 0; i < 256; i++) {
			if (!isSpriteModeMappingUsed((std::uint8_t)i)) {
				return i;
			}
		}
		return -1;
	}
	CScriptArray* getSpriteModeIndexMapping(std::uint8_t index) {
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		CScriptArray* result = CScriptArray::Create(owner->GetEngine()->GetTypeInfoByDecl("array<uint8>"), 256);
		if (auto& mapping = owner->spriteModeMappings[index]) {
			std::memcpy(result->At(0), mapping->Index, 256);
		}
		return result;
	}
	jjPAL* getSpriteModeColorMapping(std::uint8_t index) {
		jjPAL* result = jjPAL::Create();
		if (auto& mapping = ScriptLoader::FromActiveContext<LevelScriptLoader>()->spriteModeMappings[index]) {
			*result = mapping->Colors;
		} else {
			for (std::int32_t i = 0; i < 256; i++) {
				jjPALCOLOR black;
				result->setColorEntry((std::uint8_t)i, black);
			}
		}
		return result;
	}

	bool jjMaskedPixel(std::int32_t xPixel, std::int32_t yPixel) {
		// Extended: the right and bottom edge of a region belong to it, so this is one pixel (it was 2x2)
		return IsRegionMasked(AABBf((float)xPixel, (float)yPixel, (float)xPixel, (float)yPixel));
	}
	bool jjMaskedPixelLayer(std::int32_t xPixel, std::int32_t yPixel, std::uint8_t layer) {
		// Only the sprite layer has collision masks in this engine, so the layer argument is ignored
		return jjMaskedPixel(xPixel, yPixel);
	}
	bool jjMaskedHLine(std::int32_t xPixel, std::int32_t lineLength, std::int32_t yPixel) {
		if (lineLength <= 0) {
			return false;
		}
		return IsRegionMasked(AABBf((float)xPixel, (float)yPixel, (float)(xPixel + lineLength - 1), (float)yPixel));
	}
	bool jjMaskedHLineLayer(std::int32_t xPixel, std::int32_t lineLength, std::int32_t yPixel, std::uint8_t layer) {
		return jjMaskedHLine(xPixel, lineLength, yPixel);
	}
	bool jjMaskedVLine(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength) {
		if (lineLength <= 0) {
			return false;
		}
		return IsRegionMasked(AABBf((float)xPixel, (float)yPixel, (float)xPixel, (float)(yPixel + lineLength - 1)));
	}
	bool jjMaskedVLineLayer(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength, std::uint8_t layer) {
		return jjMaskedVLine(xPixel, yPixel, lineLength);
	}
	std::int32_t jjMaskedTopVLine(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength) {
		// Extended: the distance of the topmost masked pixel, or lineLength + 1
		if (lineLength > 0 && jjMaskedVLine(xPixel, yPixel, lineLength)) {
			for (std::int32_t i = 0; i < lineLength; i++) {
				if (jjMaskedPixel(xPixel, yPixel + i)) {
					return i;
				}
			}
		}
		return lineLength + 1;
	}
	std::int32_t jjMaskedTopVLineLayer(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength, std::uint8_t layer) {
		return jjMaskedTopVLine(xPixel, yPixel, lineLength);
	}

	// TODO

	// Extended: the level's module music, as JJ2+ does it with BASS; -1 and nothing where no module plays (headless runs
	// included, so scripts see the same there in both ports)
#if defined(WITH_AUDIO)
	AudioStreamPlayer* LevelScriptLoader::GetLevelMusic() const {
		return (_levelHandler != nullptr ? _levelHandler->_music.get() : nullptr);
	}
	static AudioStreamPlayer* ScriptModule() {
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return (_this != nullptr ? _this->GetLevelMusic() : nullptr);
	}
#endif
	static IAudioReader::ModulePosition ScriptModulePosition() {
#if defined(WITH_AUDIO)
		if (auto* music = ScriptModule()) {
			return music->getModulePosition();
		}
#endif
		return {};
	}
	void jjSetModPosition(std::int32_t order, std::int32_t row, bool reset) {
#if defined(WITH_AUDIO)
		if (auto* music = ScriptModule(); music != nullptr && order >= 0 && row >= 0) {
			music->setModulePosition(order, row, reset);
		}
#endif
	}
	void jjSlideModChannelVolume(std::int32_t channel, float volume, std::int32_t milliseconds) {
#if defined(WITH_AUDIO)
		if (auto* music = ScriptModule(); music != nullptr && std::isfinite(volume)) {
			music->slideModuleChannelVolume(channel, volume, milliseconds);
		}
#endif
	}
	std::int32_t jjGetModOrder() {
		return ScriptModulePosition().Order;
	}
	std::int32_t jjGetModRow() {
		return ScriptModulePosition().Row;
	}
	std::int32_t jjGetModTempo() {
		return ScriptModulePosition().Tempo;
	}
	void jjSetModTempo(std::uint8_t tempo) {
#if defined(WITH_AUDIO)
		if (auto* music = ScriptModule(); music != nullptr && tempo > 0) {
			music->setModuleTempo(tempo);
		}
#endif
	}
	std::int32_t jjGetModSpeed() {
		return ScriptModulePosition().Speed;
	}
	void jjSetModSpeed(std::uint8_t speed) {
#if defined(WITH_AUDIO)
		if (auto* music = ScriptModule(); music != nullptr && speed > 0) {
			music->setModuleSpeed(speed);
		}
#endif
	}

	std::uint32_t getCustomSetID(std::uint8_t index) {
		return mCOUNT + index;
	}
}

namespace Jazz2::Scripting
{
	bool LevelScriptLoader::IsScriptObject(Actors::ActorBase* actor)
	{
		return runtime_cast<Legacy::ScriptLegacyObject>(actor) != nullptr;
	}
}

#endif
