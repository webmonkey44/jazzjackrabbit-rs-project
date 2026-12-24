#pragma once

#include "../UI/Menu/HelpSection.h"

#if defined(WITH_ANGELSCRIPT) || defined(DOXYGEN_GENERATING_OUTPUT)

#include "../Compatibility/JJ2OriginalData.h"
#include "ScriptLoader.h"
#include "JJ2PlusDefinitions.h"
#include "ScriptParticles.h"
#include "../ILevelHandler.h"
#include "../EventType.h"
#include "../Resources.h"
#include "../../nCine/Base/BitArray.h"

namespace nCine
{
	class AudioStreamPlayer;
}

namespace Jazz2::Actors::Weapons
{
	class ShotBase;
}

namespace Jazz2::UI
{
	class HUD;
}

namespace nCine
{
	class AudioBuffer;
}

namespace Jazz2::Compatibility
{
	class AnimSetMapping;
	class EventConverter;
}

namespace Jazz2::Resources
{
	struct GenericGraphicResource;
}

namespace Jazz2::Scripting
{
	namespace Legacy
	{
		class jjPLAYER;
	}

	/**
		@brief Specifies a part to be drawn in @ref LevelScriptLoader::OnDraw()
		
		Identifies an individual HUD element a script may override or augment while drawing, such as the
		weapon ammo, health, lives, player timer, score or the game mode specific overlay. It is passed
		to the draw callback so the script can render or customize that particular part.
	*/
	enum class DrawType
	{
		WeaponAmmo,
		Health,
		Lives,
		PlayerTimer,
		Score,
		GameModeHUD
	};

	class AnimTable;

	/**
		@brief Binds an **AngelScript** script file to @ref LevelHandler and executes the script
		
		@experimental
	*/
	class LevelScriptLoader : public ScriptLoader
	{
		friend class Legacy::jjPLAYER;
		friend class Legacy::jjPAL;

	public:
		/** @brief Returns the pool of `jjParticles` */
		ScriptParticles& GetParticles();
		/** @brief Counts tiles added by the script; returns how many times that happened before (Extended) */
		std::int32_t CountAddedTiles(std::uint32_t count) {
			numberOfTiles += count;
			return addedTileSets++;
		}
		/** @brief Returns how many tile sets the script added (Extended) */
		std::int32_t GetAddedTileSets() const {
			return addedTileSets;
		}
		/** @brief Removes a natively spawned object without a trace */
		static void RemoveNativeObject(Actors::ActorBase* actor);
		/** @brief Adds the lights scripts gave to natively spawned objects */
		void OnEmitLights(SmallVectorImpl<LightEmitter>& lights);
		/**
		 * @brief Creates a new instance and binds the specified script to the level handler
		 *
		 * @param levelHandler  Level handler the script is bound to
		 * @param scriptPath    Path to the script file to load
		 */
		LevelScriptLoader(LevelHandler* levelHandler, StringView scriptPath);
		~LevelScriptLoader();

#if defined(WITH_AUDIO)
		/** @brief Extended: the level's music (JJ2+ scripts' module controls), or `nullptr` */
		nCine::AudioStreamPlayer* GetLevelMusic() const;
#endif

		/** @brief Returns the level handler this script is bound to */
		LevelHandler* GetLevelHandler() const {
			return _levelHandler;
		}

		/** @brief Returns the weapon section of the level's MLLE data (Extended) */
		ArrayView<const std::uint8_t> GetMlleWeapons() const;

		/**
		 * @brief Plays a sound sample by its original sample index (see `SOUND::Sample`)
		 *
		 * Loads and caches the sample on first use. Returns the player, or `nullptr` if the sample couldn't be played.
		 */
		std::shared_ptr<AudioBufferPlayer> PlaySample(const Vector2f& pos, std::int32_t sampleId, std::int32_t volume, std::int32_t frequency, bool sourceRelative, std::int32_t loopChannel);
		/** @brief Returns `true` if the given built-in sample is available (loading it on first query) */
		bool IsSampleLoaded(std::int32_t sampleId);
		/** @brief Loads a custom sample from the given content path, overriding the sample at the given index */
		bool LoadSample(std::int32_t sampleId, StringView path);

		/**
		 * @brief Resolves the graphic resource for an original JJ2 animation set and animation index
		 *
		 * Taken from the game's own files, loading the set on first use. Returns `nullptr`
		 * if unavailable. Used by the canvas sprite-drawing functions.
		 */
		Resources::GenericGraphicResource* ResolveSpriteGraphic(std::int32_t setID, std::int32_t animation, std::int32_t frame);

		/** @brief Returns the animations and frames scripts see (Extended) */
		AnimTable& GetAnimTable();

		/** @brief Whether layer 8 scrolls (Extended, `jjUseLayer8Speeds`) */
		bool _useLayer8Speeds = false;
		/** @brief Changes the original JJ2 event of a tile, and what it became in this engine (Extended) */
		void ChangeOriginalEvent(std::int32_t x, std::int32_t y, std::uint32_t value);
		/** @brief Returns what the converted level doesn't have, `nullptr` if it was converted by an older version (Extended) */
		Compatibility::JJ2OriginalData* GetOriginalData() const;

		/**
		 * @brief Spawns an object from an original JJ2 event ID at the given pixel position
		 *
		 * Converts the event to a native type, registers it, and returns a script object ID (or 0 on failure). Used by
		 * `jjAddObject`.
		 */
		std::int32_t AddObjectFromEvent(std::uint8_t eventId, float xPixel, float yPixel);
		/**
		 * @brief Returns the live actor for a script object ID previously returned by @ref AddObjectFromEvent
		 *
		 * Returns `nullptr` if it no longer exists. Used by `jjObjects`.
		 */
		Actors::ActorBase* GetScriptObject(std::int32_t objectId);

		/**
		 * @brief Spawns a script-controlled object whose behavior function drives it each frame
		 *
		 * A host actor applies its velocity, calls the behavior over the jjOBJ, and syncs the position back. Returns a
		 * script object ID. Used by `jjAddObject` when a custom behavior function is supplied.
		 */
		std::int32_t AddScriptControlledObject(std::uint8_t eventId, float xPixel, float yPixel, asIScriptFunction* behaviorFunc);

		/**
		 * @brief Returns the persistent `jjLAYER` proxy bound to the given level layer index
		 *
		 * Creates and populates it from the engine layer on first access (or returns `nullptr` if the index is out of
		 * range). The returned handle is AddRef'd for the caller. Used by `jjLayers`.
		 */
		Legacy::jjLAYER* GetLayerProxy(std::int32_t index);
		/** @brief Returns the engine's index of JJ2 layer 1-8, or -1 (Extended) */
		std::int32_t MapScriptLayer(std::int32_t jj2Layer);
		/** @brief Returns JJ2 layer 1-8 without a reference of its own, or `nullptr` (Extended) */
		Legacy::jjLAYER* FindLayer(std::int32_t jj2Layer);
		/** @brief Creates an empty layer that is not in the drawing order (Extended) */
		Legacy::jjLAYER* CreateLayer(std::int32_t width, std::int32_t height);
		/** @brief Applies what the script changed in the object to the engine's layer (Extended) */
		void PushLayerProperties(Legacy::jjLAYER* layer, bool all);

		/** @{ @name Extended */

		/** @brief Queues a world sprite for this frame (jjDrawSprite* from scripts), `layerZ` is the JJ2 layer number */
		void DrawWorldSprite(Resources::GenericGraphicResource* base, float x, float y, std::int32_t direction, float scaleX, float scaleY,
			std::int32_t layerZ, std::uint32_t mode, std::uint8_t param, std::int32_t angle = 0);

		/** @brief Draws the players an onPlayerDraw() changed the frame, mode, angle, scale or place of, this frame */
		void DrawScriptPlayers();
		/** @brief The in-game menu's Help (JJ2+): this game mode's default page, then what `onHelp()` made of them (Extended) */
		void GetHelpPages(SmallVector<UI::Menu::HelpPage, 0>& pages);
		/** @brief The morphing explosions of this tick (@ref Legacy::jjPLAYER::MorphLeft) */
		void SpawnMorphExplosions();

		/** @brief Returns the persistent preset object of a JJ2 event (`jjObjectPresets[id]`), not AddRef'd */
		Legacy::jjOBJ* GetPreset(std::uint8_t eventId);
		/** @brief Extended: returns the object of a natively-spawned actor, or `nullptr` */
		Legacy::jjOBJ* GetNativeObject(std::int32_t id) {
			auto it = _nativeObjects.find(id);
			return (it != _nativeObjects.end() && !it->second.Actor.expired() ? it->second.Object : nullptr);
		}
		/** @brief Extended: the object of an ID that scripts see (script-controlled or native), not AddRef'd, or `nullptr` */
		Legacy::jjOBJ* GetObjectByID(std::int32_t id);
		/** @brief Extended: remembers the object a number was given (see `_slotObjects`) */
		void KeepSlotObject(std::int32_t id, Legacy::jjOBJ* obj);
		/** @brief Extended: the object a number was last given, which may be gone (not AddRef'd), or `nullptr` */
		Legacy::jjOBJ* GetSlotObject(std::int32_t id) {
			auto it = _slotObjects.find(id);
			return (it != _slotObjects.end() ? it->second : nullptr);
		}
		/** @brief Extended: spawns a copy of the preset of the event when the script gave it a behavior (-1: it has none) */
		std::int32_t AddObjectFromPreset(std::uint8_t eventId, float xPixel, float yPixel, std::uint16_t creatorID, std::uint32_t creatorType);
		/** @brief Extended: `jjPLAYER::getObjectHitForce()` */
		std::int32_t GetObjectHitForce(Actors::Player* player, const Legacy::jjOBJ* target);
		/** @brief Extended: what a pickup collected through a script object does besides its points */
		void GrantPickupEffect(std::uint8_t eventId, Actors::Player* player);
		/** @brief Extended: a player touching a script object; `true` when the script's handling took it */
		void TouchScriptObjects();
		bool BulletHitsObjects(Legacy::ScriptLegacyObject* wrapper);
		void BlastObjects(Legacy::jjOBJ* src, std::int32_t maxDistance);
		void TickScriptObjects();
		// jjGameTicks goes on; so do jjActiveGameTicks and jjRenderFrame (one player, a frame drawn a tick)
		void AdvanceGameTicks(std::int32_t ticks) {
			_gameTicks += ticks;
			gameTicksSpentWhileActive = (std::uint32_t)_gameTicks;
			renderFrame = _gameTicks;
		}
		bool ShotHitsObject(Actors::Weapons::ShotBase* shot, Actors::ActorBase* target);
		Legacy::jjOBJ* NativeShotObject(Actors::Weapons::ShotBase* shot);
		std::int32_t FireObjectBullet(Legacy::jjOBJ* obj, std::uint8_t eventId);
		/** @brief Runs a built-in behavior once (only JJ2's bullets are emulated); false if it isn't one */
		bool RunNativeBehavior(Legacy::jjOBJ* obj, std::uint32_t behavior);
		void RunToaster(Legacy::jjOBJ* obj);
		void PathMovement(Legacy::jjOBJ* obj);
		void RunTnt(Legacy::jjOBJ* obj);
		void RunExplosion(Legacy::jjOBJ* obj, bool second);
		void BreakBarrel(Legacy::jjOBJ* by, Legacy::jjOBJ* barrel);
		void RunBouncer(Legacy::jjOBJ* obj, bool pu);
		std::int32_t FirePlayerBullet(Actors::Player* player, std::uint8_t gun, bool depleteAmmo, bool requireAmmo, std::uint32_t direction, const float* angle);
		bool OnPlayerTouch(Actors::Player* player, Actors::ActorBase* other);
		/** @brief Extended: `jjPLAYER::objectHit()` as JJ2+ handles it */
		bool ObjectHitByPlayer(Legacy::jjOBJ* target, Legacy::jjPLAYER* player, std::int32_t force, std::uint32_t handling);
		/** @brief Extended: `jjOBJ::objectHit()` (@p bullet hitting @p target) as JJ2+ handles it */
		void ObjectHitByBullet(Legacy::jjOBJ* bullet, Legacy::jjOBJ* target, std::uint32_t handling);
		/** @brief Extended: calls the onObjectHit method of the object's behavior class or else the global hook */
		bool CallObjectHitHook(Legacy::jjOBJ* obj, Legacy::jjOBJ* bullet, Legacy::jjPLAYER* player, std::int32_t force);
		/** @brief Extended: returns the engine's actor of a natively-spawned object, or `nullptr` */
		Actors::ActorBase* GetNativeActor(Legacy::jjOBJ* obj);
		/** @brief Extended: takes the natively-spawned objects' state from their actors (before a script runs) */
		void PullNativeObjects();
		/** @brief Extended: gives what a script changed to the actors */
		void PushNativeObjects();
		/** @brief Extended: returns the settings of a weapon (1-9) */
		Legacy::jjWEAPON* GetWeapon(std::int32_t index) {
			return &_weapons[index >= 1 && index <= 9 ? index : 0];
		}
		/** @brief Extended: returns the settings of a character */
		Legacy::jjCHARACTER* GetCharacter(std::int32_t index) {
			return &_characters[index >= 0 && index < 6 ? index : 0];
		}
		/**
		 * @brief Spawns a script object for an event of the given type when the script gave its preset a behavior
		 *
		 * Called by the event spawner for events of the event map. Returns `nullptr` when the event is not overridden.
		 */
		std::shared_ptr<Actors::ActorBase> SpawnPresetOverride(EventType type, const Actors::ActorActivationDetails& details);
		/** @brief Extended: whether the actor hosts a script object (jjOBJ) */
		static bool IsScriptObject(Actors::ActorBase* actor);
		/** @brief Registers a script object under a free object ID (1 .. jjObjectMax - 1, reused) and returns it */
		std::int32_t RegisterScriptObject(const std::shared_ptr<Actors::ActorBase>& actor);

		/** @} */

		/** @brief Returns list of players */
		ArrayView<Actors::Player* const> GetPlayers() const;

		/** @brief Overrides what the specified player believes one of its controls is doing for the rest of the frame */
		void OverridePlayerInput(Actors::Player* player, PlayerAction action, bool value);

		/** @brief Returns script backing store for specified player */
		jjPLAYER* GetPlayerBackingStore(Actors::Player* player);
		/** @overload */
		jjPLAYER* GetPlayerBackingStore(std::int32_t playerIndex);

		/** @brief Called when a level is loaded */
		void OnLevelLoad();
		/** @brief Called when a level begins */
		void OnLevelBegin();
		/** @brief Called when a level reloads */
		void OnLevelReload();
		/** @brief Called when a level updates (on the beginning of each frame) */
		void OnLevelUpdate(float timeMult);
		/** @brief Called when a level callback is triggered */
		void OnLevelCallback(Actors::ActorBase* initiator, std::uint8_t* eventParams);
		/** @brief Called when a part of viewport or HUD is drawn */
		bool OnDraw(UI::HUD* hud, Actors::Player* player, const Rectf& view, DrawType type);
		/** @brief Called when a player dies */
		void OnPlayerDied(Actors::Player* player, Actors::ActorBase* collider);

		/** @brief JJ2+ textured background settings, kept here and written to JJ2 layer 8 (Extended) */
		struct TexturedBGState {
			bool Init = false;
			bool Used = false;
			bool Stars = false;
			std::int32_t Style = 0;
			std::uint8_t Fade[3] = {};
			float FadeX = 0.5f;
			float FadeY = 0.5f;
		};
		/** @brief Returns the textured background settings, read from JJ2 layer 8 the first time (Extended) */
		TexturedBGState& GetTexturedBG();
		/** @brief Writes the textured background settings to JJ2 layer 8 (Extended) */
		void ApplyTexturedBG();
		/** @brief Applies the level's palette again, as `MLLE::ReapplyPalette()` (Extended) */
		void ReapplyLevelPalette() {
			jjBackupPalette.apply();
		}
		/** @brief `jjOBJ::grantPickup()`: maybe a gem or carrot in front of the object, every 8th of a player a fast fire (Extended) */
		void GrantPickup(const Legacy::jjOBJ* obj, std::int32_t playerIndex, std::int32_t frequency);
		/** @brief Draws a swinging vine of a jjAnimFrames frame on a canvas or (canvas null) in the level (Extended) */
		void DrawScriptVine(Legacy::jjCANVAS* canvas, float xPixel, float yPixel, std::uint32_t sprite, std::int32_t length, std::int32_t curvature,
			std::uint32_t mode, std::uint8_t param, std::int8_t layerZ);
		/** @brief The texture, texture coordinates and size of a JJ2 tile number or one of its quarters (Extended) */
		bool ResolveJJ2TileGraphic(std::uint16_t value, std::uint32_t quadrant, Texture*& texture, Vector4f& texCoords, Vector2f& size, bool& indexed);
		/** @brief Extended: jjAddObject() of a bullet with its own behavior: a script object flying by the emulated one, run once at once (-1: the event isn't a bullet) */
		std::int32_t AddBulletObject(std::uint8_t eventId, float x, float y, std::uint16_t creatorID, std::uint32_t creatorType);
		/** @brief Extended: jjTILE (a static tile, or `0x8000 | index` for an animated one) */
		bool IsValidTile(std::uint16_t id);
		std::uint8_t GetTileFps(std::uint16_t id);
		void SetTileFps(std::uint16_t id, std::uint8_t fps);
		void GetTileFrames(std::uint16_t id, SmallVector<std::uint16_t, 0>& frames);
		bool SetTileFrames(std::uint16_t id, const SmallVector<std::uint16_t, 0>& frames, bool pingPong, std::uint16_t wait, std::uint16_t randomWait, std::uint16_t pingPongWait);
		/** @brief Throws the players within `maxDistance` of a point away from it, as an RF blast does (Extended: jjOBJ::blast()) */
		// Extended: @p src, when a player made it, also hurts the others near it in a game mode where players hurt each other
		void BlastPlayers(float x, float y, float maxDistance, Legacy::jjOBJ* src = nullptr);
		/** @brief The palette offset a graphic is drawn with in a sprite mode, -1 for a graphic that is not indexed (Extended) */
		std::int32_t GetSpritePaletteOffset(bool indexed, std::uint32_t mode, std::uint8_t param);
		/** @brief Draws JJ2+ text in the letters of the font whose first frame is `font`, on a canvas or (canvas null) in the level (Extended) */
		void DrawScriptText(Legacy::jjCANVAS* canvas, float xPixel, float yPixel, StringView text, std::uint32_t font, const Legacy::jjTEXTAPPEARANCE& look,
			std::int32_t amp, std::uint32_t spriteMode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		/** @brief Draws JJ2+ text by a `STRING::Mode` (Extended) */
		void DrawScriptTextByMode(Legacy::jjCANVAS* canvas, float xPixel, float yPixel, StringView text, std::uint32_t font, std::uint32_t mode, std::uint8_t param,
			std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		/** @brief The first frame of the font of a `STRING::Size` (Extended) */
		std::uint32_t GetFontFirstFrame(std::uint32_t size);
		/** @brief Sets the colour of darkness, the level's ambient colour (Extended) */
		void SetDarknessColor(std::uint8_t red, std::uint8_t green, std::uint8_t blue);
		/** @brief Sets the fade colour to a colour of `jjPalette` (Extended) */
		void SetFadeColorFromPalette(std::uint8_t index);
		/** @brief Returns ticks run so far, as `jjGameTicks` (Extended) */
		std::int32_t GetGameTicks() const {
			return _gameTicks;
		}

	protected:
		String OnProcessInclude(StringView includePath, StringView scriptPath) override;
		void OnProcessPragma(StringView content, ScriptContextType& contextType) override;

		/** @brief Called before a script function is called */
		void OnBeforeScriptCall();
		/** @brief Called after a script function is called */
		void OnAfterScriptCall();

	private:
		LevelHandler* _levelHandler;
		asIScriptFunction* _onLevelUpdate;
		std::int32_t _onLevelUpdateLastFrame;
		// Extended: jjGameTicks, the ticks run so far (0 at the level's load, 1 in the first onMain(), as in JJ2+)
		std::int32_t _gameTicks = 0;
		TexturedBGState _texturedBG;
		// Extended: how many pickups grantPickup() gave each player
		std::uint32_t _grantedPickups[4] = {};
		// The palette rows of SPRITE::PALSHIFT by shift, acquired by first use and released with the level (-1 not yet)
		std::int32_t _shiftedPalettes[256];
		asIScriptFunction* _onDrawAmmo;
		asIScriptFunction* _onDrawHealth;
		asIScriptFunction* _onDrawLives;
		asIScriptFunction* _onDrawPlayerTimer;
		asIScriptFunction* _onDrawScore;
		asIScriptFunction* _onDrawGameModeHUD;
		HashMap<std::int32_t, asITypeInfo*> _eventTypeToTypeInfo;
		BitArray _enabledCallbacks;
		bool _mlleSetupAdded = false;
		// Extended: the folder of the level's script, searched for its includes before "Source"
		String _scriptDir;
		HashMap<std::uint8_t, std::unique_ptr<jjPLAYER>> _playerBackingStore;
		// Extended: each player's jjPLAYERDRAW for onPlayerDraw()
		HashMap<std::uint8_t, jjPLAYERDRAW> _playerDraws;

		// Lazily-built mapping of original JJ2 sample indices to converted asset paths (only allocated once a script
		// actually plays a sample, so non-scripting and silent sessions pay nothing)
		std::unique_ptr<Compatibility::AnimSetMapping> _sampleMapping;
		// Cache of loaded sample buffers keyed by sample index (a null entry marks a sample that failed to load, to
		// avoid repeatedly trying to open a missing file)
		HashMap<std::int32_t, std::unique_ptr<nCine::AudioBuffer>> _scriptSamples;
		// Currently playing looped samples keyed by their channel, so a later call on the same channel can replace them
		HashMap<std::int32_t, std::shared_ptr<AudioBufferPlayer>> _loopedSamples;

		// Lazily-built mapping of original JJ2 (animation set, animation) indices to converted graphics assets (only
		// allocated once a script draws a sprite, so non-drawing sessions pay nothing)
		std::unique_ptr<Compatibility::AnimSetMapping> _animMapping;

		// Lazily-built converter from original JJ2 event IDs to native event types (for script object spawning), and a
		// registry of script-spawned objects keyed by a generated ID (weak, since the level owns the actor)
		std::unique_ptr<Compatibility::EventConverter> _eventConverter;
		HashMap<std::int32_t, std::weak_ptr<Actors::ActorBase>> _scriptObjects;
		std::int32_t _nextScriptObjectId = 1;

		// Extended: animation sets loaded by scripts (keyed by set ID), the presets of the JJ2 events and which native
		// event types they now spawn
		std::shared_ptr<AnimTable> _animTable;
		// Extended: the objects natively spawned by scripts, as scripts see them, and the actors' values last seen there:
		// taken from the actors before a script runs, what it changed goes back after
		struct NativeObject {
			std::weak_ptr<Actors::ActorBase> Actor;
			Legacy::jjOBJ* Object = nullptr;
			Vector2f Pos;
			Vector2f Speed;
			std::int8_t Energy = 0;
			// A pickup a script added, once knocked loose: 1 the tick it is (still STILL), 2 falling as JJ2's (FLOAT),
			// moved by StepFloatingPickup()
			std::uint8_t Float = 0;
		};
		void StepFloatingPickup(NativeObject& native);
		HashMap<std::int32_t, NativeObject> _nativeObjects;
		// The object each number was last given (one reference each), so a deleted one still reads as it was left
		// until the number is reused, as in JJ2+ (st177)
		HashMap<std::int32_t, Legacy::jjOBJ*> _slotObjects;
		static void PullNativeObject(NativeObject& native);
		std::unique_ptr<ScriptParticles> _particles;
		void UpdateParticles();
		// Gives the object the values JJ2 has for its event
		void ApplyPreset(Legacy::jjOBJ* obj, std::uint8_t eventId);
		// The natively spawned objects a script gave a behavior of its own: from now on it controls them
		void HandOverNativeObjects();
		// Puts @p obj into the level (takes over the reference) under the number @p id, or a new one if it is 0
		std::int32_t HostScriptObject(Legacy::jjOBJ* obj, std::int32_t id);

		Legacy::jjWEAPON _weapons[10];
		Legacy::jjCHARACTER _characters[6];

		Legacy::jjOBJ* _presets[256] = {};
		HashMap<std::uint16_t, std::uint8_t> _presetOverrides;
		bool _presetOverridesDirty = true;
		void RebuildPresetOverrides();

		// Persistent jjLAYER proxies keyed by engine layer index, created lazily when a script first accesses jjLayers[i].
		// Each holds one AddRef'd reference (released in the destructor); SyncLayerProperties pushes their writable fields
		// into the engine layer descriptions every frame so direct property writes (e.g., layer.xSpeed = N) take effect.
		HashMap<std::int32_t, Legacy::jjLAYER*> _layerProxies;
		// Extended: indices of the layers scripts made
		SmallVector<std::int32_t, 0> _scriptLayers;

		// Pushes every cached jjLAYER proxy's writable properties (speeds, offsets, repeat, speed models) into the engine
		// tile-map layer descriptions; called once per frame from OnLevelUpdate. No proxies = no cost.
		void SyncLayerProperties();

		// Resolves (loading and caching on first use) the sample buffer for the given index, or `nullptr` if unavailable
		nCine::AudioBuffer* ResolveSampleBuffer(std::int32_t sampleId);

		// Captures the level's loaded palette into jjPalette/jjBackupPalette (called once at construction, before any
		// script runs, so scripts see the level palette and can restore it via jjPAL::reset())
		void CaptureLevelPalette();

		// Global scripting variables
		static constexpr std::int32_t FLAG_HFLIPPED_TILE = 0x1000;
		static constexpr std::int32_t FLAG_VFLIPPED_TILE = 0x2000;
		static constexpr std::int32_t FLAG_ANIMATED_TILE = 0x8000;

		jjPAL jjPalette;
		jjPAL jjBackupPalette;

		std::int32_t jjObjectCount = 0;
		std::int32_t jjObjectMax = 2048;

		std::int32_t gameMode = 0;
		std::int32_t customMode = 0;
		std::int32_t partyMode = 0;

		bool jjAutoWeaponChange = true;
		std::uint32_t jjScriptModuleID = 0;
		std::uint32_t gameTicksSpentWhileActive = 0;
		std::int32_t renderFrame = 0;

		bool versionTSF = true;
		bool isServer = false;
		bool jjDeactivatingBecauseOfDeath = false;

		std::int32_t DifficultyForNextLevel = 0;
		std::int32_t DifficultyAtLevelStart = 0;

		std::uint32_t numberOfTiles = 0;
		std::int32_t addedTileSets = 0;

		bool parLowDetail = false;
		std::int32_t colorDepth = 0;
		/** @brief Sets `jjResolutionWidth/Height`, `jjSubscreenWidth/Height` and `jjColorDepth` from the view */
		void UpdateVideoGlobals();
		std::int32_t checkedMaxSubVideoWidth = 0;
		std::int32_t checkedMaxSubVideoHeight = 0;
		std::int32_t realVideoW = 0;
		std::int32_t realVideoH = 0;
		std::int32_t subVideoW = 0;
		std::int32_t subVideoH = 0;

		bool snowing = false;
		bool snowingOutdoors = false;
		std::uint8_t snowingIntensity = 0;
		std::int32_t snowingType = 0;

		std::int32_t maxScore = 0;

		std::int32_t waterLightMode = 0;
		std::int32_t waterInteraction = 0;

		std::uint8_t ChatKey = 0;

		bool soundEnabled = false;
		bool soundFXActive = false;
		bool musicActive = false;
		std::int32_t soundFXVolume = false;
		std::int32_t musicVolume = false;
		std::int32_t levelEcho = 0;

		bool warpsTransmuteCoins = true;
		bool delayGeneratedCrateOrigins = false;

		bool g_levelHasFood = true;

		// Extended: the rules as they are in a local JJ2+ game
		bool checkedFireball = false;
		bool checkedAllowMouseAim = false;
		bool checkedAllowReady = false;
		bool checkedAllowWalljump = false;
		bool alwaysRunning = false;
		bool checkedFriendlyFire = false;
		bool mouseAim = false;
		bool checkedNoBlink = false;
		bool checkedNoMovement = false;
		bool testQuirksMode = false;
		bool showEmptyHearts = false;
		bool checkedStrongPowerups = true;
		bool doZombiesAlreadyExist = false;
		bool playersStickToSlopes = true;
		std::uint8_t eventAtLastMaskedPixel = 0;

	public:
		struct SpriteModeMapping {
			std::uint8_t Index[256] = {};
			Legacy::jjPAL Colors;
			bool Used = false;
		};
		std::unique_ptr<SpriteModeMapping> spriteModeMappings[256];

		const Legacy::jjPAL& GetScriptPalette() const {
			return jjPalette;
		}
		/** @brief `jjWaterLighting`: 0 NONE, 1 GLOBAL, 3 LAGUNICUS */
		std::int32_t GetWaterLightMode() const {
			return waterLightMode;
		}

	private:
		std::int32_t enforceAmbientLighting = 0;

		LevelScriptLoader(const LevelScriptLoader&) = delete;
		LevelScriptLoader& operator=(const LevelScriptLoader&) = delete;

		Actors::ActorBase* CreateActorInstance(StringView typeName);

		static void RegisterBuiltInFunctions(asIScriptEngine* engine);
		void RegisterLegacyFunctions(asIScriptEngine* engine);
		void RegisterStandardFunctions(asIScriptEngine* engine, asIScriptModule* module);

		static std::uint8_t asGetDifficulty();
		static bool asIsReforged();
		static std::int32_t asGetLevelWidth();
		static std::int32_t asGetLevelHeight();
		static float asGetElapsedFrames();
		static float asGetAmbientLight();
		static void asSetAmbientLight(float value);
		static float asGetWaterLevel();
		static void asSetWaterLevel(float value);

		static void asPreloadMetadata(const String& path);
		static void asRegisterSpawnable(std::int32_t eventType, const String& typeName);
		static std::shared_ptr<Actors::ActorBase> asRegisterSpawnableCallback(const Actors::ActorActivationDetails& details);
		static void asSpawnEvent(std::int32_t eventType, std::int32_t x, std::int32_t y);
		static void asSpawnEventParams(std::int32_t eventType, std::int32_t x, std::int32_t y, const CScriptArray& eventParams);
		static void asSpawnType(const String& typeName, std::int32_t x, std::int32_t y);
		static void asSpawnTypeParams(const String& typeName, std::int32_t x, std::int32_t y, const CScriptArray& eventParams);

		static void asChangeLevel(std::int32_t exitType, const String& path);
		static void asShowLevelText(const String& text);
		static void asSetWeather(std::uint8_t weatherType, std::uint8_t intensity);

		static std::int32_t GetDifficulty();
		static std::int32_t SetDifficulty(std::int32_t value);

		static String get_jjMusicFileName();
		String ScriptMusicFileName();
		String _musicFileName;
		bool _musicFileNameSet = false;

		static String get_jjHelpStrings(std::uint32_t index);
		static void set_jjHelpStrings(std::uint32_t index, const String& text);

		static void jjAlert(const String& text, bool sendToAll, std::uint32_t size);
		static void jjPrint(const String& text, bool timestamp);
		static void jjDebug(const String& text, bool timestamp);
		static void jjChat(const String& text, bool teamchat);
		static void jjConsole(const String& text, bool sendToAll);
		static void jjSpy(const String& text);

		static float get_layerXOffset(std::uint8_t id);
		static float set_layerXOffset(std::uint8_t id, float value);
		static float get_layerYOffset(std::uint8_t id);
		static float set_layerYOffset(std::uint8_t id, float value);
		static std::int32_t get_layerWidth(std::uint8_t id);
		static std::int32_t get_layerRealWidth(std::uint8_t id);
		static std::int32_t get_layerRoundedWidth(std::uint8_t id);
		static std::int32_t get_layerHeight(std::uint8_t id);
		static float get_layerXSpeed(std::uint8_t id);
		static float set_layerXSpeed(std::uint8_t id, float value);
		static float get_layerYSpeed(std::uint8_t id);
		static float set_layerYSpeed(std::uint8_t id, float value);
		static float get_layerXAutoSpeed(std::uint8_t id);
		static float set_layerXAutoSpeed(std::uint8_t id, float value);
		static float get_layerYAutoSpeed(std::uint8_t id);
		static float set_layerYAutoSpeed(std::uint8_t id, float value);
		static bool get_layerHasTiles(std::uint8_t id);
		static bool set_layerHasTiles(std::uint8_t id, bool value);
		static bool get_layerTileHeight(std::uint8_t id);
		static bool set_layerTileHeight(std::uint8_t id, bool value);
		static bool get_layerTileWidth(std::uint8_t id);
		static bool set_layerTileWidth(std::uint8_t id, bool value);
		static bool get_layerLimitVisibleRegion(std::uint8_t id);
		static bool set_layerLimitVisibleRegion(std::uint8_t id, bool value);

		static void setLayerXSpeedSeamlessly(std::uint8_t id, float newspeed, bool newSpeedIsAnAutoSpeed);
		static void setLayerYSpeedSeamlessly(std::uint8_t id, float newspeed, bool newSpeedIsAnAutoSpeed);

		static void jjDrawPixel(float xPixel, float yPixel, std::uint8_t color, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawRectangle(float xPixel, float yPixel, std::int32_t width, std::int32_t height, std::uint8_t color, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawSprite(float xPixel, float yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, std::int8_t direction, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawSpriteFromCurFrame(float xPixel, float yPixel, std::uint32_t sprite, std::int8_t direction, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawResizedSprite(float xPixel, float yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, float xScale, float yScale, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawResizedSpriteFromCurFrame(float xPixel, float yPixel, std::uint32_t sprite, float xScale, float yScale, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawRotatedSprite(float xPixel, float yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, std::int32_t angle, float xScale, float yScale, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawRotatedSpriteFromCurFrame(float xPixel, float yPixel, std::uint32_t sprite, std::int32_t angle, float xScale, float yScale, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawSwingingVineSpriteFromCurFrame(float xPixel, float yPixel, std::uint32_t sprite, std::int32_t length, std::int32_t curvature, spriteType mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawTile(float xPixel, float yPixel, std::uint16_t tile, std::uint32_t tileQuadrant, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawString(float xPixel, float yPixel, const String& text, std::uint32_t size, std::uint32_t mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static void jjDrawStringEx(float xPixel, float yPixel, const String& text, std::uint32_t size, const jjTEXTAPPEARANCE& appearance, std::uint8_t param1, spriteType spriteMode, std::uint8_t param2, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
		static std::int32_t jjGetStringWidth(const String& text, std::uint32_t size, const jjTEXTAPPEARANCE& style);

		static bool get_jjTriggers(std::uint8_t id);
		static bool set_jjTriggers(std::uint8_t id, bool value);
		static bool jjSwitchTrigger(std::uint8_t id);
		static bool jjTakeScreenshot(const String& filename);

		static bool isNumberedASFunctionEnabled(std::uint8_t id);
		static bool setNumberedASFunctionEnabled(std::uint8_t id, bool value);
		static void reenableAllNumberedASFunctions();

		static float getWaterLevel();
		static float getWaterLevel2();
		static float setWaterLevel(float value, bool instant);
		static float get_waterChangeSpeed();
		static float set_waterChangeSpeed(float value);
		static std::int32_t get_waterLayer();
		static std::int32_t set_waterLayer(std::int32_t value);
		static void setWaterGradient(std::uint8_t red1, std::uint8_t green1, std::uint8_t blue1, std::uint8_t red2, std::uint8_t green2, std::uint8_t blue2);
		static void setWaterGradientFromColors(jjPALCOLOR color1, jjPALCOLOR color2);
		static void setWaterGradientToTBG();
		static void resetWaterGradient();
		static void triggerRock(std::uint8_t id);
		static void cycleTo(const String& filename, bool warp, bool fast);
		static void jjNxt(bool warp, bool fast);
		static bool getKeyDown(std::uint8_t key);
		static bool jjMusicLoad(const String& filename, bool forceReload, bool temporary);
		static void jjMusicStop();
		static void jjMusicPlay();
		static void jjMusicPause();
		static void jjMusicResume();

		static bool jjSendPacket(const jjSTREAM& packet, std::int32_t toClientID, std::uint32_t toScriptModuleID);

	};
}

#endif