#if defined(WITH_ANGELSCRIPT)

#include <cstdlib>
#include "LevelScriptLoader.h"
#include "ScriptFiles.h"
#include "ScriptGeneric.h"
#include "AnimTable.h"
#include "RegisterMath.h"
#include "RegisterRef.h"
#include "RegisterString.h"
#include "RegisterArray.h"
#include "RegisterDictionary.h"
#include "MlleSetup.h"
#if defined(WITH_IMGUI)
#	include "RegisterImGuiBindings.h"
#endif
#include "ScriptActorWrapper.h"
#include "ScriptPlayerWrapper.h"

#include "../ContentResolver.h"
#include "../LevelHandler.h"
#include "../PreferencesCache.h"
#include "../Actors/ActorBase.h"
#include "../Actors/Player.h"
#include "../Compatibility/AnimSetMapping.h"
#include "../Compatibility/EventConverter.h"
#include "../Compatibility/JJ2Strings.h"
#include "../UI/InGameConsole.h"

#include "../../nCine/Application.h"
#include "../../nCine/Base/Random.h"

#if defined(DEATH_TRACE)
#	define AS_LOG_EXCEPTION(ctx)																						\
		do {																											\
			std::int32_t column = 0; const char* sectionName = nullptr;													\
			std::int32_t line = ctx->GetExceptionLineNumber(&column, &sectionName);										\
			LOGE("{}:{}({}) ‡ An exception \"{}\" occurred in \"{}\". Please correct the code and try again.",			\
				sectionName, line, column, ctx->GetExceptionString(), ctx->GetExceptionFunction()->GetDeclaration());	\
		} while (false)
#else
#	define AS_LOG_EXCEPTION(ctx) do {} while (false)
#endif

// Without namespace for shorter log messages
static void asScript(String& msg)
{
	LOGI("{}", msg.data());
}

namespace Jazz2::Scripting
{
	static float asFractionf(float v)
	{
		float intPart;
		return modff(v, &intPart);
	}

	static std::int32_t asRandom()
	{
		return Random().Next();
	}

	static std::int32_t asRandom(std::int32_t max)
	{
		return Random().Fast(0, max);
	}

	static float asRandom(float min, float max)
	{
		return Random().FastFloat(min, max);
	}

	LevelScriptLoader::LevelScriptLoader(LevelHandler* levelHandler, StringView scriptPath)
		: _levelHandler(levelHandler), _onLevelUpdate(nullptr), _onLevelUpdateLastFrame(-1), _onDrawAmmo(nullptr),
			_onDrawHealth(nullptr), _onDrawLives(nullptr), _onDrawPlayerTimer(nullptr), _onDrawScore(nullptr), _onDrawGameModeHUD(nullptr),
			_enabledCallbacks(NoInit, 256)
	{
		for (auto& offset : _shiftedPalettes) {
			offset = -1;
		}
		// Extended: jjDifficultyOrig is the difficulty at the level's start (as jjDifficulty gives it), and the
		// sound flags say sound is on, as the Rust port has them (they were never set: 0 and false)
		switch (levelHandler->_difficulty) {
			case GameDifficulty::Easy: DifficultyAtLevelStart = 0; break;
			case GameDifficulty::Hard: DifficultyAtLevelStart = 2; break;
			default: DifficultyAtLevelStart = 1; break;
		}
		soundEnabled = soundFXActive = musicActive = true;
		// Extended: the weapons and characters as JJ2+ 6.6d has them in a local game (read from it by a script)
		std::memset(_weapons, 0, sizeof(_weapons));
		std::memset(_characters, 0, sizeof(_characters));
		for (std::int32_t i = 0; i < 10; i++) {
			auto& w = _weapons[i];
			w.multiplier = (i == 6 ? 32 : 1);
			w.maximum = -1;
			w.gemsLost = w.gemsLostPowerup = (i == 4 || i == 5 || i >= 7 ? 10 : 3);
			w.style = (i == 4 || i == 5 || i == 7 ? 1 : (i == 6 ? 2 : 0));		// MISSILE, POPCORN
			w.spread = (i == 3 ? 5 : (i == 5 ? 3 : (i == 6 ? 8 : (i == 8 ? 7 : 0))));	// ICE, RF, TOASTER, GUN8
			w.defaultSample = true;
			w.comesFromGunCrates = (i >= 1 && i <= 6);
			w.gradualAim = (i == 8);
			w.replacedByBubbles = (i == 6);
			w.infinite = w.replenishes = w.replacedByShield = w.allowed = w.comesFromBirds = (i == 1);
		}
		for (std::int32_t i = 0; i < 3; i++) {
			// Jazz, Spaz and Lori; birds and the frog have nothing of these
			auto& c = _characters[i];
			c.airJump = (i == 1 ? airjumpSPAZ : airjumpHELICOPTER);
			c.groundJump = (i == 1 ? groundjumpSPAZ : (i == 2 ? groundjumpLORI : groundjumpJAZZ));
			c.doubleJumpCountMax = (i == 1 ? 1 : 0);
			c.doubleJumpYSpeed = (i == 1 ? -8.0f : 0.0f);
			c.helicopterDurationMax = 9999999;
			c.helicopterYSpeed = 1.0f;
			c.canHurt = c.canRun = c.morphBoxCycle = true;
		}

		if (auto* tileMap = _levelHandler->TileMap()) {
			numberOfTiles = (std::uint32_t)tileMap->GetMainTileCount();
		}

		// Try to load the script
		HashMap<String, bool> DefinedSymbols = {
#if defined(DEATH_TARGET_ANDROID)
			{ "TARGET_ANDROID"_s, true },
#elif defined(DEATH_TARGET_APPLE)
			{ "TARGET_APPLE"_s, true },
#	if defined(DEATH_TARGET_IOS)
			{ "TARGET_IOS"_s, true },
#	endif
#elif defined(DEATH_TARGET_EMSCRIPTEN)
			{ "TARGET_EMSCRIPTEN"_s, true },
#elif defined(DEATH_TARGET_WINDOWS)
			{ "TARGET_WINDOWS"_s, true },
#	if defined(DEATH_TARGET_WINDOWS_RT)
			{ "TARGET_WINDOWS_RT"_s, true },
#	endif
#elif defined(DEATH_TARGET_SWITCH)
			{ "TARGET_SWITCH"_s, true },
#elif defined(DEATH_TARGET_UNIX)
			{ "TARGET_UNIX"_s, true },
#endif

#if defined(DEATH_TARGET_BIG_ENDIAN)
			{ "TARGET_BIG_ENDIAN"_s, true },
#endif

#if defined(RHI_GL_PROFILE_ES)
			{ "RHI_GL_PROFILE_ES"_s, true },
#endif
#if defined(WITH_AUDIO)
			{ "WITH_AUDIO"_s, true },
#endif
#if defined(WITH_VORBIS)
			{ "WITH_VORBIS"_s, true },
#endif
#if defined(WITH_OPENMPT)
			{ "WITH_OPENMPT"_s, true },
#endif
#if defined(WITH_XMP)
			{ "WITH_XMP"_s, true },
#endif
#if defined(WITH_IMGUI)
			{ "WITH_IMGUI"_s, true },
#endif
#if defined(WITH_THREADS)
			{ "WITH_THREADS"_s, true },
#endif
			{ "MAX_AMMUNITION"_s, true },
			{ "Resurrection"_s, true }
		};

		_scriptDir = fs::GetDirectoryName(fs::GetAbsolutePath(scriptPath));
		SetScriptDir(_scriptDir);
		auto contextType = AddScriptFromFile(scriptPath, DefinedSymbols);
		if (contextType == ScriptContextType::Unknown) {
			LOGE("Cannot compile the script. Please correct the code and try again.");
#if defined(DEATH_DEBUG)
			levelHandler->_console->WriteLine(UI::MessageLevel::Error, "Cannot compile the script. Please correct the code and try again."_s);
#endif
			return;
		}

		SetContextType(contextType);
		RegisterBuiltInFunctions(GetEngine());
		switch (GetContextType()) {
			case ScriptContextType::Legacy:
				LOGD("Compiling script with \"Legacy\" context");
#if defined(DEATH_DEBUG)
				levelHandler->_console->WriteLine(UI::MessageLevel::Debug, "Compiling script with \"Legacy\" context"_s);
#endif
				RegisterLegacyFunctions(GetEngine());
				break;
			case ScriptContextType::Standard:
				LOGD("Compiling script with \"Standard\" context");
#if defined(DEATH_DEBUG)
				levelHandler->_console->WriteLine(UI::MessageLevel::Debug, "Compiling script with \"Standard\" context"_s);
#endif
				RegisterStandardFunctions(GetEngine(), GetMainModule());
				break;
		}

		ScriptBuildResult r = Build();
		if (r != ScriptBuildResult::Success) {
			LOGE("Cannot compile the script. Please correct the code and try again.");
#if defined(DEATH_DEBUG)
			levelHandler->_console->WriteLine(UI::MessageLevel::Error, "Cannot compile the script. Please correct the code and try again."_s);
#endif
			return;
		}

		LOGD("Script compiled successfully.");

		// Enable all callbacks by default
		_enabledCallbacks.setAll();

		switch (GetContextType()) {
			case ScriptContextType::Legacy:
				_onLevelUpdate = GetMainModule()->GetFunctionByDecl("void onMain()");
				_onDrawAmmo = GetMainModule()->GetFunctionByDecl("bool onDrawAmmo(jjPLAYER@ player, jjCANVAS@ canvas)");
				_onDrawHealth = GetMainModule()->GetFunctionByDecl("bool onDrawHealth(jjPLAYER@ player, jjCANVAS@ canvas)");
				_onDrawLives = GetMainModule()->GetFunctionByDecl("bool onDrawLives(jjPLAYER@ player, jjCANVAS@ canvas)");
				_onDrawPlayerTimer = GetMainModule()->GetFunctionByDecl("bool onDrawPlayerTimer(jjPLAYER@ player, jjCANVAS@ canvas)");
				_onDrawScore = GetMainModule()->GetFunctionByDecl("bool onDrawScore(jjPLAYER@ player, jjCANVAS@ canvas)");
				_onDrawGameModeHUD = GetMainModule()->GetFunctionByDecl("bool onDrawGameModeHUD(jjPLAYER@ player, jjCANVAS@ canvas)");
				break;
			case ScriptContextType::Standard:
				_onLevelUpdate = GetMainModule()->GetFunctionByDecl("void onLevelUpdate(float)");
				// TODO: Add draw callbacks
				break;
		}

		// Snapshot the level's palette so scripts see it via jjPalette and can restore it via jjPAL::reset()
		CaptureLevelPalette();
	}

	ArrayView<const std::uint8_t> LevelScriptLoader::GetMlleWeapons() const
	{
		return { _levelHandler->_mlleWeapons.data(), _levelHandler->_mlleWeapons.size() };
	}

	void LevelScriptLoader::CaptureLevelPalette()
	{
		auto palettes = ContentResolver::Get().GetPalettes();
		for (std::int32_t i = 0; i < ContentResolver::ColorsPerPalette; i++) {
			std::uint32_t c = palettes[i];
			jjPALCOLOR col;
			col.red = (std::uint8_t)(c & 0xFF);
			col.green = (std::uint8_t)((c >> 8) & 0xFF);
			col.blue = (std::uint8_t)((c >> 16) & 0xFF);
			jjPalette.setColorEntry((std::uint8_t)i, col);
			jjBackupPalette.setColorEntry((std::uint8_t)i, col);
		}
	}

	String LevelScriptLoader::OnProcessInclude(StringView includePath, StringView scriptPath)
	{
		// Skip MLLE files, because it's handled natively (Extended: except for the weapons, which are script objects)
		if (includePath.hasPrefix("MLLE-Include-"_s) && includePath.hasSuffix(".asc"_s)) {
			bool withWeapons = includePath.hasSuffix("w.asc"_s);
			if (!_mlleSetupAdded) {
				_mlleSetupAdded = true;
				std::string code = MlleSetupScript;
				auto fill = [&code](const char* mark, const char* text) {
					code.replace(code.find(mark), std::strlen(mark), text);
				};
				fill("/*HEAD*/", withWeapons ? MlleSetupHead : "");
				fill("/*HOOK*/", withWeapons ? MlleSetupHook : "");
				fill("/*ARGS*/", withWeapons ? MlleSetupArgs : "");
				fill("/*APPLY*/", withWeapons ? MlleSetupApply : "");
				GetMainModule()->AddScriptSection("MLLE", code.data(), code.size());
			}
			if (!withWeapons) {
				return {};
			}
			includePath = "SEweapon.asc"_s;
		}

		// TODO: Allow multiple search paths
		//return ConstructPath(includePath, path);

		// Extended: JAZZ2_INCLUDE_DIR=DIR is searched first (script checks against files outside of "Source")
		if (const char* testDir = std::getenv("JAZZ2_INCLUDE_DIR")) {
			String testPath = fs::FindPathCaseInsensitive(fs::CombinePath(StringView(testDir), includePath));
			if (fs::IsReadableFile(testPath)) {
				return testPath;
			}
		}

		// Extended: next to the level's script (a pack's level keeps its includes in its own folder), then "Source"
		if (!_scriptDir.empty()) {
			String nearPath = fs::FindPathCaseInsensitive(fs::CombinePath(_scriptDir, includePath));
			if (fs::IsReadableFile(nearPath)) {
				return nearPath;
			}
		}

		auto sourcePath = ContentResolver::Get().GetSourcePath();
		return fs::FindPathCaseInsensitive(fs::CombinePath(sourcePath, includePath));
	}

	void LevelScriptLoader::OnProcessPragma(StringView content, ScriptContextType& contextType)
	{
		// #pragma target Jazz² Resurrection - Changes script context type to Standard
		if (content == "target Jazz² Resurrection"_s || content == "target Jazz2 Resurrection"_s) {
			contextType = ScriptContextType::Standard;
		}
	}

	void LevelScriptLoader::OnBeforeScriptCall()
	{
		PullNativeObjects();
	}

	void LevelScriptLoader::OnAfterScriptCall()
	{
		PushNativeObjects();
		for (auto& p : _playerBackingStore) {
			p.second->SyncPropertiesFromBackingStore();
		}
	}

	void LevelScriptLoader::OnLevelLoad()
	{
		// Extended: the globals only now, as they may ask for the players (jjLocalPlayerCount); the same as JJ2+ does
		UpdateVideoGlobals();
		OnBeforeScriptCall();
		if (!InitializeGlobals()) {
			LOGE("Cannot initialize the script. Please correct the code and try again.");
			_onLevelUpdate = _onDrawAmmo = _onDrawHealth = _onDrawLives = _onDrawPlayerTimer = _onDrawScore = _onDrawGameModeHUD = nullptr;
		}

		asIScriptFunction* func = GetMainModule()->GetFunctionByDecl("void onLevelLoad()");
		if (func == nullptr) {
			OnAfterScriptCall();
			return;
		}

		asIScriptContext* ctx = GetEngine()->RequestContext();

		ctx->Prepare(func);
		std::int32_t r = ctx->Execute();
		if (r == asEXECUTION_EXCEPTION) {
			AS_LOG_EXCEPTION(ctx);
		}

		GetEngine()->ReturnContext(ctx);
		OnAfterScriptCall();
	}

	void LevelScriptLoader::OnLevelBegin()
	{
		asIScriptFunction* func = GetMainModule()->GetFunctionByDecl("void onLevelBegin()");
		if (func == nullptr) {
			return;
		}

		OnBeforeScriptCall();
		asIScriptContext* ctx = GetEngine()->RequestContext();

		ctx->Prepare(func);
		std::int32_t r = ctx->Execute();
		if (r == asEXECUTION_EXCEPTION) {
			AS_LOG_EXCEPTION(ctx);
		}

		GetEngine()->ReturnContext(ctx);
		OnAfterScriptCall();
	}

	void LevelScriptLoader::OnLevelReload()
	{
		// As JJ2+ (st136): the hooks go on running through a death, jjGameTicks counting on. The level's frames went
		// back to the checkpoint, which the ticks are worked out from: the next tick (and the water's) is moved back
		// with them, else no onMain()/onPlayer() would run until the frames had caught up again
		std::int32_t next = (std::int32_t)(_levelHandler->_elapsedFrames * (70.0f / 60.0f)) + 1;
		if (_onLevelUpdateLastFrame > next) {
			std::int32_t back = _onLevelUpdateLastFrame - next;
			_onLevelUpdateLastFrame = next;
			_levelHandler->_waterTick -= back;
		}

		asIScriptFunction* func = GetMainModule()->GetFunctionByDecl("void onLevelReload()");
		if (func == nullptr) {
			return;
		}

		OnBeforeScriptCall();
		asIScriptContext* ctx = GetEngine()->RequestContext();

		ctx->Prepare(func);
		std::int32_t r = ctx->Execute();
		if (r == asEXECUTION_EXCEPTION) {
			AS_LOG_EXCEPTION(ctx);
		}

		GetEngine()->ReturnContext(ctx);
		OnAfterScriptCall();
	}

	void LevelScriptLoader::UpdateVideoGlobals()
	{
		// As JJ2+ has them from the start (not only in the onDraw hooks): the view's size, and the color depth of a
		// game in 16-bit color, which is what the ports draw like (and what Rust gives)
		Vector2i view = _levelHandler->GetViewSize();
		if ((view.X <= 0 || view.Y <= 0) && !ContentResolver::Get().IsHeadless()) {
			// onLevelLoad() runs before the level gets its viewport (SetStateHandler()), JJ2+ already has its screen:
			// the size the view will have
			Vector2i res = theApplication().GetResolution();
			if (res.X > 0 && res.Y > 0) {
				view = Rendering::UpscaleRenderPass::CalculateViewSize(res.X, res.Y, LevelHandler::DefaultWidth, LevelHandler::DefaultHeight);
			}
		}
		if (view.X > 0 && view.Y > 0) {
			checkedMaxSubVideoWidth = realVideoW = subVideoW = view.X;
			checkedMaxSubVideoHeight = realVideoH = subVideoH = view.Y;
		}
		colorDepth = 16;
	}

	void LevelScriptLoader::OnLevelUpdate(float timeMult)
	{
		UpdateVideoGlobals();
		if (_animTable != nullptr) {
			_animTable->ReleaseRetired();
		}

		switch (GetContextType()) {
			case ScriptContextType::Legacy: {
				asIScriptFunction* onPlayer = GetMainModule()->GetFunctionByDecl("void onPlayer(jjPLAYER@)");
				// Runs before onPlayer() within the same tick, which is where a script belongs that wants to
				// change what the player believes its controls are doing (see jjPLAYER's key properties)
				asIScriptFunction* onPlayerInput = GetMainModule()->GetFunctionByDecl("void onPlayerInput(jjPLAYER@)");
				// Extended: once a tick for each player after the objects are touched, without a screen too (so what a
				// script does there is the same everywhere); what it leaves is drawn (Player::_scriptDraw)
				asIScriptFunction* onPlayerDraw = GetMainModule()->GetFunctionByDecl("void onPlayerDraw(jjPLAYERDRAW&)");

				if (_onLevelUpdate == nullptr && onPlayer == nullptr && onPlayerInput == nullptr && onPlayerDraw == nullptr && _particles == nullptr && _scriptObjects.empty()) {
					std::int32_t next = (std::int32_t)(_levelHandler->_elapsedFrames * (70.0f / 60.0f)) + 1;
					if (next > _onLevelUpdateLastFrame) {
						AdvanceGameTicks(next - _onLevelUpdateLastFrame);
					}
					_levelHandler->AdvanceWaterTo(next - 1);
					_onLevelUpdateLastFrame = next;
					break;
				}

				// Legacy context requires fixed frame count per second
				OnBeforeScriptCall();
				asIScriptContext* ctx = GetEngine()->RequestContext();

				// It should update at 70 FPS instead of 60 FPS
				std::int32_t currentFrame = (std::int32_t)(_levelHandler->_elapsedFrames * (70.0f / 60.0f));
				while (_onLevelUpdateLastFrame <= currentFrame) {
					AdvanceGameTicks(1);
					// Extended: the water moves at the start of the tick
					_levelHandler->AdvanceWaterTo(_onLevelUpdateLastFrame);
					// JJ2 runs the objects first in a tick (they see its jjGameTicks before onMain() does), so one
					// made in onMain() starts in the next tick
					TickScriptObjects();
					SpawnMorphExplosions();
					UpdateParticles();
					if (onPlayerInput != nullptr) {
						for (auto* player : _levelHandler->_players) {
							ctx->Prepare(onPlayerInput);

							jjPLAYER* p = GetPlayerBackingStore(player);
							ctx->SetArgObject(0, p);

							std::int32_t r = ctx->Execute();
							if (r == asEXECUTION_EXCEPTION) {
								AS_LOG_EXCEPTION(ctx);
							}
						}
					}
					// As JJ2+ 6.6d (st181): onPlayer() for each player, then onMain()
					if (onPlayer != nullptr) {
						for (auto* player : _levelHandler->_players) {
							ctx->Prepare(onPlayer);

							jjPLAYER* p = GetPlayerBackingStore(player);
							ctx->SetArgObject(0, p);

							std::int32_t r = ctx->Execute();
							if (r == asEXECUTION_EXCEPTION) {
								AS_LOG_EXCEPTION(ctx);
								// Don't call the method again if an exception occurs
								//_onLevelUpdate = nullptr;
							}
						}
					}
					if (_onLevelUpdate != nullptr) {
						ctx->Prepare(_onLevelUpdate);
						std::int32_t r = ctx->Execute();
						if (r == asEXECUTION_EXCEPTION) {
							AS_LOG_EXCEPTION(ctx);
							// Don't call the method again if an exception occurs
							//_onLevelUpdate = nullptr;
						}
					}
					// JJ2 lets the players touch the objects once a tick, after onMain() and onPlayer()
					TouchScriptObjects();
					if (onPlayerDraw != nullptr) {
						for (auto* player : _levelHandler->_players) {
							jjPLAYER* p = GetPlayerBackingStore(player);
							jjPLAYERDRAW& d = _playerDraws[player->GetPlayerIndex()];
							p->FillDraw(d);
							jjPLAYERDRAW defaults = d;

							ctx->Prepare(onPlayerDraw);
							ctx->SetArgAddress(0, &d);
							std::int32_t r = ctx->Execute();
							if (r == asEXECUTION_EXCEPTION) {
								AS_LOG_EXCEPTION(ctx);
							}

							auto& s = player->_scriptDraw;
							s.Sprite = d.sprite;
							s.GunFlash = d.gunFlash;
							s.Trail = d.trail;
							s.Shields = d.Shields;
							s.LightType = (std::uint8_t)d.lightType;
							s.Light = d.light;
							s.Offset = Vector2f(d.xOffset, d.yOffset);
							s.SpriteMode = (std::uint32_t)d.spriteMode;
							s.SpriteParam = d.spriteParam;
							s.CurFrame = d.curFrame;
							s.Angle = d.angle;
							s.Scale = Vector2f(d.xScale, d.yScale);
							s.Custom = (d.spriteMode != defaults.spriteMode || d.spriteParam != defaults.spriteParam || d.curFrame != defaults.curFrame ||
								d.angle != defaults.angle || d.xScale != defaults.xScale || d.yScale != defaults.yScale ||
								d.xOffset != 0.0f || d.yOffset != 0.0f);
							player->_hasScriptDraw = true;
						}
					}
					_onLevelUpdateLastFrame++;
				}

				GetEngine()->ReturnContext(ctx);
				OnAfterScriptCall();
				DrawScriptPlayers();
				break;
			}
			case ScriptContextType::Standard: {
				_onLevelUpdateLastFrame = (int32_t)_levelHandler->_elapsedFrames;
				if (_onLevelUpdate == nullptr) {
					break;
				}

				// Standard context supports floating frame rate
				OnBeforeScriptCall();
				asIScriptContext* ctx = GetEngine()->RequestContext();

				ctx->Prepare(_onLevelUpdate);
				ctx->SetArgFloat(0, timeMult);
				std::int32_t r = ctx->Execute();
				if (r == asEXECUTION_EXCEPTION) {
					AS_LOG_EXCEPTION(ctx);
					// Don't call the method again if an exception occurs
					_onLevelUpdate = nullptr;
				}

				GetEngine()->ReturnContext(ctx);
				OnAfterScriptCall();
				break;
			}
		}

		for (auto* player : _levelHandler->_players) {
			auto it = _playerBackingStore.find(player->GetPlayerIndex());
			if (it != _playerBackingStore.end()) {
				if (it->second->_timerState == 1) { // STARTED
					it->second->_timerLeft -= timeMult;
					LOGD("Player timer decremented ({})", it->second->_timerLeft);
					if (it->second->_timerLeft <= 0.0f) {
						it->second->_timerState = 0; // STOPPED
						asIScriptFunction* func = (asIScriptFunction*)it->second->_timerCallback;
						if (func == nullptr) {
							func = GetMainModule()->GetFunctionByName("onPlayerTimerEnd");
							if (func == nullptr) {
								continue;
							}
						}

						func->AddRef();	// Extended: the callback may replace itself while it runs
						OnBeforeScriptCall();
						asIScriptContext* ctx = GetEngine()->RequestContext();

						ctx->Prepare(func);

						std::int32_t typeId = 0;
						if (func->GetParam(0, &typeId) >= 0) {
							if ((typeId & (asTYPEID_OBJHANDLE | asTYPEID_APPOBJECT)) == (asTYPEID_OBJHANDLE | asTYPEID_APPOBJECT)) {
								asITypeInfo* typeInfo = GetEngine()->GetTypeInfoById(typeId);
								if (typeInfo->GetName() == "jjPLAYER"_s) {
									jjPLAYER* p = GetPlayerBackingStore(player);
									ctx->SetArgObject(0, p);
								}
							}
						}

						std::int32_t r = ctx->Execute();
						if (r == asEXECUTION_EXCEPTION) {
							AS_LOG_EXCEPTION(ctx);
						}

						GetEngine()->ReturnContext(ctx);
						func->Release();
						OnAfterScriptCall();
					}
				}
			}
		}

		// Push any script-modified jjLAYER properties into the engine layer descriptions (no-op if no jjLayers accessed)
		SyncLayerProperties();
	}

	void LevelScriptLoader::OnLevelCallback(Actors::ActorBase* initiator, uint8_t* eventParams)
	{
		std::uint32_t callbackId = eventParams[0];
		if (!_enabledCallbacks[callbackId]) {
			return;
		}

		if (eventParams[2]) { // Vanish
			_enabledCallbacks.reset(callbackId);
		}

		char funcName[32];
		std::size_t length = formatInto(funcName, "onFunction{}", callbackId);
		funcName[length] = '\0';

		asIScriptFunction* func = GetMainModule()->GetFunctionByName(funcName);
		if (func != nullptr) {
			OnBeforeScriptCall();
			asIScriptContext* ctx = GetEngine()->RequestContext();

			ctx->Prepare(func);

			std::int32_t paramIdx = 0;
			std::int32_t typeId = 0;
			if (func->GetParam(paramIdx, &typeId) >= 0) {
				if ((typeId & (asTYPEID_OBJHANDLE | asTYPEID_APPOBJECT)) == (asTYPEID_OBJHANDLE | asTYPEID_APPOBJECT)) {
					asITypeInfo* typeInfo = GetEngine()->GetTypeInfoById(typeId);
					if (typeInfo->GetName() == "jjPLAYER"_s) {
						if (auto* player = runtime_cast<Actors::Player>(initiator)) {
							jjPLAYER* p = GetPlayerBackingStore(player);
							ctx->SetArgObject(0, p);
						} else {
							// Player is required but wasn't provided
							return;
						}
					}
					paramIdx++;
				}
			}
			if (func->GetParam(paramIdx, &typeId) >= 0) {
				if (typeId == asTYPEID_BOOL || typeId == asTYPEID_INT8 || typeId == asTYPEID_UINT8) {
					ctx->SetArgByte(1, eventParams[1]);
					paramIdx++;
				}
			}

			std::int32_t r = ctx->Execute();
			if (r == asEXECUTION_EXCEPTION) {
				AS_LOG_EXCEPTION(ctx);
			}

			GetEngine()->ReturnContext(ctx);
			OnAfterScriptCall();
			return;
		}

		LOGW("Callback function \"{}\" was not found in the script. Please correct the code and try again.", funcName);
	}

	bool LevelScriptLoader::OnDraw(UI::HUD* hud, Actors::Player* player, const Rectf& view, DrawType type)
	{
		asIScriptFunction* func;
		switch (type) {
			case DrawType::WeaponAmmo: func = _onDrawAmmo; break;
			case DrawType::Health: func = _onDrawHealth; break;
			case DrawType::Lives: func = _onDrawLives; break;
			case DrawType::PlayerTimer: func = _onDrawPlayerTimer; break;
			case DrawType::Score: func = _onDrawScore; break;
			case DrawType::GameModeHUD: func = _onDrawGameModeHUD; break;
			default: func = nullptr; break;
		}

		bool overrideDraw = false;
		if (func != nullptr) {
			// TODO: Move this somewhere
			checkedMaxSubVideoWidth = (std::int32_t)view.W;
			checkedMaxSubVideoHeight = (std::int32_t)view.H;
			realVideoW = (std::int32_t)view.W;
			realVideoH = (std::int32_t)view.H;
			subVideoW = (std::int32_t)view.W;
			subVideoH = (std::int32_t)view.H;

			OnBeforeScriptCall();
			asIScriptContext* ctx = GetEngine()->RequestContext();

			ctx->Prepare(func);

			jjPLAYER* p = GetPlayerBackingStore(player);
			ctx->SetArgObject(0, p);

			jjCANVAS* canvasWrapper = new(asAllocMem(sizeof(jjCANVAS))) jjCANVAS(hud, view); // TODO: Cache this object ???
			ctx->SetArgObject(1, canvasWrapper);

			std::int32_t r = ctx->Execute();
			if (r == asEXECUTION_FINISHED) {
				overrideDraw = (ctx->GetReturnByte() != 0);
			} else if (r == asEXECUTION_EXCEPTION) {
				AS_LOG_EXCEPTION(ctx);
			}

			GetEngine()->ReturnContext(ctx);
			OnAfterScriptCall();

			// TODO
			asFreeMem(canvasWrapper);
		}
		
		return overrideDraw;
	}

	void LevelScriptLoader::OnPlayerDied(Actors::Player* player, Actors::ActorBase* collider)
	{
		auto it = _playerBackingStore.find(player->GetPlayerIndex());
		if (it != _playerBackingStore.end()) {
			if (!it->second->_timerPersists) {
				it->second->_timerState = 0; // STOPPED
			}
		}

		asIScriptFunction* func = GetMainModule()->GetFunctionByName("onRoast");
		if (func != nullptr) {
			OnBeforeScriptCall();
			asIScriptContext* ctx = GetEngine()->RequestContext();

			ctx->Prepare(func);

			std::int32_t typeId = 0;
			if (func->GetParam(0, &typeId) >= 0) {
				if ((typeId & (asTYPEID_OBJHANDLE | asTYPEID_APPOBJECT)) == (asTYPEID_OBJHANDLE | asTYPEID_APPOBJECT)) {
					asITypeInfo* typeInfo = GetEngine()->GetTypeInfoById(typeId);
					if (typeInfo->GetName() == "jjPLAYER"_s) {
						jjPLAYER* p = GetPlayerBackingStore(player);
						ctx->SetArgObject(0, p);
					}
				}
			}
			if (func->GetParam(1, &typeId) >= 0) {
				if ((typeId & (asTYPEID_OBJHANDLE | asTYPEID_APPOBJECT)) == (asTYPEID_OBJHANDLE | asTYPEID_APPOBJECT)) {
					asITypeInfo* typeInfo = GetEngine()->GetTypeInfoById(typeId);
					if (typeInfo->GetName() == "jjPLAYER"_s) {
						// TODO: Detect weapons properly
						if (auto* killer = runtime_cast<Actors::Player>(collider)) {
							jjPLAYER* p = GetPlayerBackingStore(killer);
							ctx->SetArgObject(0, p);
						} else {
							ctx->SetArgObject(0, nullptr);
						}
					}
				}
			}

			std::int32_t r = ctx->Execute();
			if (r == asEXECUTION_EXCEPTION) {
				AS_LOG_EXCEPTION(ctx);
			}

			GetEngine()->ReturnContext(ctx);
			OnAfterScriptCall();
		}
	}

	void LevelScriptLoader::RegisterBuiltInFunctions(asIScriptEngine* engine)
	{
		RegisterMath(engine);
		RegisterRef(engine);
		RegisterString(engine);
		RegisterArray(engine);
		RegisterDictionary(engine);
#if defined(WITH_IMGUI) && !defined(JAZZ2_SCRIPT_GENERIC)	// (lambdas: no generic wrappers)
		RegisterImGuiBindings(engine);
#endif

		// Math functions
		int r;
		r = engine->RegisterGlobalFunction("float cos(float)", JJ_FNPR(cosf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float sin(float)", JJ_FNPR(sinf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float tan(float)", JJ_FNPR(tanf, (float), float)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("float acos(float)", JJ_FNPR(acosf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float asin(float)", JJ_FNPR(asinf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float atan(float)", JJ_FNPR(atanf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float atan2(float, float)", JJ_FNPR(atan2f, (float, float), float)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("float cosh(float)", JJ_FNPR(coshf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float sinh(float)", JJ_FNPR(sinhf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float tanh(float)", JJ_FNPR(tanhf, (float), float)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("float log(float)", JJ_FNPR(logf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float log10(float)", JJ_FNPR(log10f, (float), float)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("float pow(float, float)", JJ_FNPR(powf, (float, float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float sqrt(float)", JJ_FNPR(sqrtf, (float), float)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("float ceil(float)", JJ_FNPR(ceilf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float abs(float)", JJ_FNPR(fabsf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float floor(float)", JJ_FNPR(floorf, (float), float)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float fraction(float)", JJ_FNPR(asFractionf, (float), float)); RETURN_ASSERT(r >= 0);
	}

	void LevelScriptLoader::RegisterLegacyFunctions(asIScriptEngine* engine)
	{
		// JJ2+ Declarations (provided by JJ2+ team on 2023/01/06)
		engine->SetDefaultNamespace("");
		engine->RegisterGlobalFunction("float jjSin(uint angle)", JJ_FN(get_sinTable));
		engine->RegisterGlobalFunction("float jjCos(uint angle)", JJ_FN(get_cosTable));
		engine->RegisterGlobalFunction("uint jjRandom()", JJ_FN(RandWord32));
		engine->RegisterGlobalFunction("uint64 jjUnixTimeSec()", JJ_FN(unixTimeSec));
		engine->RegisterGlobalFunction("uint64 jjUnixTimeMs()", JJ_FN(unixTimeMs));

		//engine->RegisterGlobalFunction("bool jjIsValidCheat(const string &in text)", asFUNCTION(stringIsCheat), asCALL_CDECL);
		//engine->RegisterGlobalProperty("const bool jjDebugF10", &F10Debug);

		engine->RegisterGlobalFunction("bool jjRegexIsValid(const string &in expression)", JJ_FN(jjRegexIsValid));
		engine->RegisterGlobalFunction("bool jjRegexMatch(const string &in text, const string &in expression, bool ignoreCase = false)", JJ_FN(jjRegexMatch));
		engine->RegisterGlobalFunction("bool jjRegexMatch(const string &in text, const string &in expression, array<string> &out results, bool ignoreCase = false)", JJ_FN(jjRegexMatchWithResults));
		engine->RegisterGlobalFunction("bool jjRegexSearch(const string &in text, const string &in expression, bool ignoreCase = false)", JJ_FN(jjRegexSearch));
		engine->RegisterGlobalFunction("bool jjRegexSearch(const string &in text, const string &in expression, array<string> &out results, bool ignoreCase = false)", JJ_FN(jjRegexSearchWithResults));
		engine->RegisterGlobalFunction("string jjRegexReplace(const string &in text, const string &in expression, const string &in replacement, bool ignoreCase= false)", JJ_FN(jjRegexReplace));

		engine->RegisterGlobalProperty("const bool jjAutoWeaponChange", &jjAutoWeaponChange);
		engine->RegisterGlobalProperty("const int jjScriptModuleID", &jjScriptModuleID);
		engine->RegisterGlobalProperty("const int jjGameTicks", &_gameTicks);
		engine->RegisterGlobalProperty("const uint jjActiveGameTicks", &gameTicksSpentWhileActive);
		engine->RegisterGlobalProperty("const int jjRenderFrame", &renderFrame);
		engine->RegisterGlobalFunction("int get_jjFPS()", JJ_FN(GetFPS));
		engine->RegisterGlobalProperty("const bool jjIsTSF", &versionTSF);
		engine->RegisterGlobalFunction("bool get_jjIsAdmin()", JJ_FN(isAdmin));
		engine->RegisterGlobalProperty("const bool jjIsServer", &isServer);
		engine->RegisterGlobalFunction("int get_jjDifficulty()", JJ_FN(GetDifficulty));
		engine->RegisterGlobalFunction("int set_jjDifficulty(int)", JJ_FN(SetDifficulty));
		engine->RegisterGlobalProperty("int jjDifficultyNext", &DifficultyForNextLevel);
		engine->RegisterGlobalProperty("const int jjDifficultyOrig", &DifficultyAtLevelStart);

		engine->RegisterGlobalFunction("string get_jjLevelFileName()", JJ_FN(getLevelFileName));
		engine->RegisterGlobalFunction("string get_jjLevelName()", JJ_FN(getCurrLevelName));
		engine->RegisterGlobalFunction("void set_jjLevelName(const string &in)", JJ_FN(setCurrLevelName));
		engine->RegisterGlobalFunction("string get_jjMusicFileName()", JJ_FN(get_jjMusicFileName));
		engine->RegisterGlobalFunction("string get_jjTilesetFileName()", JJ_FN(get_jjTilesetFileName));
		engine->RegisterGlobalProperty("const uint jjTileCount", &numberOfTiles);

		engine->RegisterGlobalFunction("string get_jjHelpStrings(uint)", JJ_FN(get_jjHelpStrings));
		engine->RegisterGlobalFunction("void set_jjHelpStrings(uint, const string &in)", JJ_FN(set_jjHelpStrings));

		engine->SetDefaultNamespace("GAME");
		engine->RegisterEnum("State");
		engine->RegisterEnumValue("State", "STOPPED", gameSTOPPED);
		engine->RegisterEnumValue("State", "STARTED", gameSTARTED);
		engine->RegisterEnumValue("State", "PAUSED", gamePAUSED);
		engine->RegisterEnumValue("State", "PREGAME", gamePREGAME);
		engine->RegisterEnumValue("State", "OVERTIME", gameOVERTIME);
		engine->RegisterEnum("Mode");
		engine->RegisterEnumValue("Mode", "SP", GM_SP);
		engine->RegisterEnumValue("Mode", "COOP", GM_COOP);
		engine->RegisterEnumValue("Mode", "BATTLE", GM_BATTLE);
		engine->RegisterEnumValue("Mode", "CTF", GM_CTF);
		engine->RegisterEnumValue("Mode", "TREASURE", GM_TREASURE);
		engine->RegisterEnumValue("Mode", "RACE", GM_RACE);
		engine->RegisterEnum("Custom");
		engine->RegisterEnumValue("Custom", "NOCUSTOM", 0);
		engine->RegisterEnumValue("Custom", "RT", 1);
		engine->RegisterEnumValue("Custom", "LRS", 2);
		engine->RegisterEnumValue("Custom", "XLRS", 3);
		engine->RegisterEnumValue("Custom", "PEST", 4);
		engine->RegisterEnumValue("Custom", "TB", 11);
		engine->RegisterEnumValue("Custom", "JB", 12);
		engine->RegisterEnumValue("Custom", "DCTF", 13);
		engine->RegisterEnumValue("Custom", "FR", 14);
		engine->RegisterEnumValue("Custom", "TLRS", 15);
		engine->RegisterEnumValue("Custom", "DOM", 16);
		engine->RegisterEnumValue("Custom", "HEAD", 17);
		engine->RegisterEnum("Connection");
		engine->RegisterEnumValue("Connection", "LOCAL", gameLOCAL);
		engine->RegisterEnumValue("Connection", "ONLINE", gameINTERNET);
		engine->RegisterEnumValue("Connection", "LAN", gameLAN_TCP);
		engine->SetDefaultNamespace("");
		engine->RegisterGlobalFunction("GAME::State get_jjGameState()", JJ_FN(get_gameState));
		engine->RegisterGlobalProperty("const GAME::Mode jjGameMode", &gameMode);
		engine->RegisterGlobalProperty("const GAME::Custom jjGameCustom", &customMode);
		engine->RegisterGlobalProperty("const GAME::Connection jjGameConnection", &partyMode);

		// TODO
		engine->RegisterObjectType("jjPLAYER", sizeof(jjPLAYER), asOBJ_REF | asOBJ_NOCOUNT);
		engine->RegisterGlobalFunction("const int get_jjPlayerCount()", JJ_FN(get_jjPlayerCount));
		engine->RegisterGlobalFunction("const int get_jjLocalPlayerCount()", JJ_FN(get_jjLocalPlayerCount));
		engine->RegisterGlobalFunction("jjPLAYER@ get_jjP()", JJ_FN(get_jjP)); // Deprecated
		engine->RegisterGlobalFunction("jjPLAYER@ get_p()", JJ_FN(get_jjP)); // Deprecated
		engine->RegisterGlobalFunction("jjPLAYER@ get_jjPlayers(uint8)", JJ_FN(get_jjPlayers));
		engine->RegisterGlobalFunction("jjPLAYER@ get_jjLocalPlayers(uint8)", JJ_FN(get_jjLocalPlayers));

		engine->SetDefaultNamespace("WEAPON");
		engine->RegisterEnum("Weapon");
		engine->RegisterEnumValue("Weapon", "BLASTER", 1);
		engine->RegisterEnumValue("Weapon", "BOUNCER", 2);
		engine->RegisterEnumValue("Weapon", "ICE", 3);
		engine->RegisterEnumValue("Weapon", "SEEKER", 4);
		engine->RegisterEnumValue("Weapon", "RF", 5);
		engine->RegisterEnumValue("Weapon", "TOASTER", 6);
		engine->RegisterEnumValue("Weapon", "TNT", 7);
		engine->RegisterEnumValue("Weapon", "GUN8", 8);
		engine->RegisterEnumValue("Weapon", "GUN9", 9);
		engine->RegisterEnumValue("Weapon", "CURRENT", 0);
		engine->RegisterEnum("Style");
		engine->RegisterEnumValue("Style", "NORMAL", wsNORMAL);
		engine->RegisterEnumValue("Style", "MISSILE", wsMISSILE);
		engine->RegisterEnumValue("Style", "POPCORN", wsPOPCORN);
		engine->RegisterEnumValue("Style", "CAPPED", wsCAPPED);
		engine->RegisterEnumValue("Style", "TUNA", wsCAPPED); // Deprecated
		engine->SetDefaultNamespace("SPREAD");
		engine->RegisterEnum("Spread");
		engine->RegisterEnumValue("Spread", "NORMAL", wspNORMAL);
		engine->RegisterEnumValue("Spread", "ICE", wspNORMALORDIRECTIONANDAIM);
		engine->RegisterEnumValue("Spread", "ICEPU", wspDIRECTIONANDAIM);
		engine->RegisterEnumValue("Spread", "RF", wspDOUBLEORTRIPLE);
		engine->RegisterEnumValue("Spread", "RFNORMAL", wspDOUBLE);
		engine->RegisterEnumValue("Spread", "RFPU", wspTRIPLE);
		engine->RegisterEnumValue("Spread", "TOASTER", wspREFLECTSFASTFIRE);
		engine->RegisterEnumValue("Spread", "GUN8", wspNORMALORBBGUN);
		engine->RegisterEnumValue("Spread", "PEPPERSPRAY", wspBBGUN);
		engine->SetDefaultNamespace("GEM");
		engine->RegisterEnum("Color");
		engine->RegisterEnumValue("Color", "RED", 1);
		engine->RegisterEnumValue("Color", "GREEN", 2);
		engine->RegisterEnumValue("Color", "BLUE", 3);
		engine->RegisterEnumValue("Color", "PURPLE", 4);
		engine->SetDefaultNamespace("SHIELD");
		engine->RegisterEnum("Shield");
		engine->RegisterEnumValue("Shield", "NONE", 0);
		engine->RegisterEnumValue("Shield", "FIRE", 1);
		engine->RegisterEnumValue("Shield", "BUBBLE", 2);
		engine->RegisterEnumValue("Shield", "WATER", 2);
		engine->RegisterEnumValue("Shield", "LIGHTNING", 3);
		engine->RegisterEnumValue("Shield", "PLASMA", 3);
		engine->RegisterEnumValue("Shield", "LASER", 4);

		engine->SetDefaultNamespace("");
		engine->RegisterObjectMethod("jjPLAYER", "int get_score() const", JJ_METHOD(jjPLAYER, get_score));
		engine->RegisterObjectMethod("jjPLAYER", "int set_score(int)", JJ_METHOD(jjPLAYER, set_score));
		engine->RegisterObjectMethod("jjPLAYER", "int get_scoreDisplayed() const", JJ_METHOD(jjPLAYER, get_scoreDisplayed));
		engine->RegisterObjectMethod("jjPLAYER", "int set_scoreDisplayed(int)", JJ_METHOD(jjPLAYER, set_scoreDisplayed));
		engine->RegisterObjectMethod("jjPLAYER", "int setScore(int score)", JJ_METHOD(jjPLAYER, setScore));
		engine->RegisterObjectMethod("jjPLAYER", "float get_xPos() const", JJ_METHOD(jjPLAYER, get_xPos));
		engine->RegisterObjectMethod("jjPLAYER", "float set_xPos(float)", JJ_METHOD(jjPLAYER, set_xPos));
		engine->RegisterObjectMethod("jjPLAYER", "float get_yPos() const", JJ_METHOD(jjPLAYER, get_yPos));
		engine->RegisterObjectMethod("jjPLAYER", "float set_yPos(float)", JJ_METHOD(jjPLAYER, set_yPos));
		engine->RegisterObjectMethod("jjPLAYER", "float get_xAcc() const", JJ_METHOD(jjPLAYER, get_xAcc));
		engine->RegisterObjectMethod("jjPLAYER", "float set_xAcc(float)", JJ_METHOD(jjPLAYER, set_xAcc));
		engine->RegisterObjectMethod("jjPLAYER", "float get_yAcc() const", JJ_METHOD(jjPLAYER, get_yAcc));
		engine->RegisterObjectMethod("jjPLAYER", "float set_yAcc(float)", JJ_METHOD(jjPLAYER, set_yAcc));
		engine->RegisterObjectMethod("jjPLAYER", "float get_xOrg() const", JJ_METHOD(jjPLAYER, get_xOrg));
		engine->RegisterObjectMethod("jjPLAYER", "float set_xOrg(float)", JJ_METHOD(jjPLAYER, set_xOrg));
		engine->RegisterObjectMethod("jjPLAYER", "float get_yOrg() const", JJ_METHOD(jjPLAYER, get_yOrg));
		engine->RegisterObjectMethod("jjPLAYER", "float set_yOrg(float)", JJ_METHOD(jjPLAYER, set_yOrg));
		engine->RegisterObjectMethod("jjPLAYER", "float get_xSpeed() const", JJ_METHOD(jjPLAYER, get_xSpeed));
		engine->RegisterObjectMethod("jjPLAYER", "float set_xSpeed(float)", JJ_METHOD(jjPLAYER, set_xSpeed));
		engine->RegisterObjectMethod("jjPLAYER", "float get_ySpeed() const", JJ_METHOD(jjPLAYER, get_ySpeed));
		engine->RegisterObjectMethod("jjPLAYER", "float set_ySpeed(float)", JJ_METHOD(jjPLAYER, set_ySpeed));
		engine->RegisterObjectMethod("jjPLAYER", "float get_jumpStrength() const", JJ_METHOD(jjPLAYER, get_jumpStrength));
		engine->RegisterObjectMethod("jjPLAYER", "float set_jumpStrength(float)", JJ_METHOD(jjPLAYER, set_jumpStrength));
		engine->RegisterObjectProperty("jjPLAYER", "int8 frozen", asOFFSET(jjPLAYER, frozen));
		engine->RegisterObjectMethod("jjPLAYER", "void freeze(bool frozen = true)", JJ_METHOD(jjPLAYER, freeze));
		engine->RegisterObjectMethod("jjPLAYER", "int get_currTile() const", JJ_METHOD(jjPLAYER, get_currTile));
		engine->RegisterObjectMethod("jjPLAYER", "bool startSugarRush(int time = 1400)", JJ_METHOD(jjPLAYER, startSugarRush));
		engine->RegisterObjectMethod("jjPLAYER", "int8 get_health() const", JJ_METHOD(jjPLAYER, get_health));
		engine->RegisterObjectMethod("jjPLAYER", "int8 set_health(int8)", JJ_METHOD(jjPLAYER, set_health));
		engine->RegisterObjectProperty("jjPLAYER", "const int warpID", asOFFSET(jjPLAYER, warpID));
		engine->RegisterObjectMethod("jjPLAYER", "int get_fastfire() const", JJ_METHOD(jjPLAYER, get_fastfire));
		engine->RegisterObjectMethod("jjPLAYER", "int set_fastfire(int)", JJ_METHOD(jjPLAYER, set_fastfire));
		engine->RegisterObjectMethod("jjPLAYER", "uint8 get_currWeapon() const", JJ_METHOD(jjPLAYER, get_currWeapon));
		engine->RegisterObjectMethod("jjPLAYER", "uint8 set_currWeapon(uint8)", JJ_METHOD(jjPLAYER, set_currWeapon));
		
		//engine->RegisterObjectMethod("jjPLAYER", "int get_lives() const", asMETHOD(jjPLAYER, get_lives), asCALL_THISCALL);
		//engine->RegisterObjectMethod("jjPLAYER", "int set_lives(int)", asMETHOD(jjPLAYER, set_lives), asCALL_THISCALL);
		engine->RegisterObjectProperty("jjPLAYER", "int lives", asOFFSET(jjPLAYER, lives));

		engine->RegisterObjectMethod("jjPLAYER", "int get_invincibility() const", JJ_METHOD(jjPLAYER, get_invincibility));
		engine->RegisterObjectMethod("jjPLAYER", "int set_invincibility(int)", JJ_METHOD(jjPLAYER, set_invincibility));
		engine->RegisterObjectMethod("jjPLAYER", "int get_blink() const", JJ_METHOD(jjPLAYER, get_blink));
		engine->RegisterObjectMethod("jjPLAYER", "int set_blink(int)", JJ_METHOD(jjPLAYER, set_blink));
		engine->RegisterObjectMethod("jjPLAYER", "int extendInvincibility(int duration)", JJ_METHOD(jjPLAYER, extendInvincibility));
		engine->RegisterObjectMethod("jjPLAYER", "int get_food() const", JJ_METHOD(jjPLAYER, get_food));
		engine->RegisterObjectMethod("jjPLAYER", "int set_food(int)", JJ_METHOD(jjPLAYER, set_food));
		engine->RegisterObjectMethod("jjPLAYER", "int get_coins() const", JJ_METHOD(jjPLAYER, get_coins));
		engine->RegisterObjectMethod("jjPLAYER", "int set_coins(int)", JJ_METHOD(jjPLAYER, set_coins));
		engine->RegisterObjectMethod("jjPLAYER", "bool testForCoins(int numberOfCoins)", JJ_METHOD(jjPLAYER, testForCoins));
		engine->RegisterObjectMethod("jjPLAYER", "int get_gems(GEM::Color) const", JJ_METHOD(jjPLAYER, get_gems));
		engine->RegisterObjectMethod("jjPLAYER", "int set_gems(GEM::Color, int)", JJ_METHOD(jjPLAYER, set_gems));
		engine->RegisterObjectMethod("jjPLAYER", "bool testForGems(int numberOfGems, GEM::Color type)", JJ_METHOD(jjPLAYER, testForGems));
		engine->RegisterObjectMethod("jjPLAYER", "int get_shieldType() const", JJ_METHOD(jjPLAYER, get_shieldType));
		engine->RegisterObjectMethod("jjPLAYER", "int set_shieldType(int)", JJ_METHOD(jjPLAYER, set_shieldType));
		engine->RegisterObjectMethod("jjPLAYER", "int get_shieldTime() const", JJ_METHOD(jjPLAYER, get_shieldTime));
		engine->RegisterObjectMethod("jjPLAYER", "int set_shieldTime(int)", JJ_METHOD(jjPLAYER, set_shieldTime));
		engine->RegisterObjectMethod("jjPLAYER", "int get_ballTime() const", JJ_METHOD(jjPLAYER, get_rolling));
		engine->RegisterObjectMethod("jjPLAYER", "int set_ballTime(int)", JJ_METHOD(jjPLAYER, set_rolling));
		engine->RegisterObjectProperty("jjPLAYER", "int boss", asOFFSET(jjPLAYER, bossNumber));
		engine->RegisterObjectProperty("jjPLAYER", "bool bossActivated", asOFFSET(jjPLAYER, bossActive));
		engine->RegisterObjectMethod("jjPLAYER", "int8 get_direction() const", JJ_METHOD(jjPLAYER, get_direction));
		engine->RegisterObjectMethod("jjPLAYER", "int8 set_direction(int8)", JJ_METHOD(jjPLAYER, set_direction));
		engine->RegisterObjectMethod("jjPLAYER", "int get_platform() const", JJ_METHOD(jjPLAYER, get_platform));
		engine->RegisterObjectMethod("jjPLAYER", "int set_platform(int)", JJ_METHOD(jjPLAYER, set_platform));
		engine->RegisterObjectProperty("jjPLAYER", "const int flag", asOFFSET(jjPLAYER, flag));
		engine->RegisterObjectProperty("jjPLAYER", "const int clientID", asOFFSET(jjPLAYER, clientID));
		engine->RegisterObjectMethod("jjPLAYER", "int8 get_playerID() const", JJ_METHOD(jjPLAYER, get_playerID));
		engine->RegisterObjectMethod("jjPLAYER", "int get_localPlayerID() const", JJ_METHOD(jjPLAYER, get_localPlayerID));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_teamRed() const property", JJ_METHOD(jjPLAYER, get_teamRed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_running() const", JJ_METHOD(jjPLAYER, get_running));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_running(bool)", JJ_METHOD(jjPLAYER, set_running));
		engine->RegisterObjectProperty("jjPLAYER", "bool alreadyDoubleJumped", asOFFSET(jjPLAYER, specialJump)); // Deprecated
		engine->RegisterObjectProperty("jjPLAYER", "int doubleJumpCount", asOFFSET(jjPLAYER, specialJump));
		engine->RegisterObjectMethod("jjPLAYER", "int get_stoned() const", JJ_METHOD(jjPLAYER, get_stoned));
		engine->RegisterObjectMethod("jjPLAYER", "int set_stoned(int)", JJ_METHOD(jjPLAYER, set_stoned));
		engine->RegisterObjectProperty("jjPLAYER", "int buttstomp", asOFFSET(jjPLAYER, buttstomp));
		engine->RegisterObjectProperty("jjPLAYER", "int helicopter", asOFFSET(jjPLAYER, helicopter));
		engine->RegisterObjectProperty("jjPLAYER", "int helicopterElapsed", asOFFSET(jjPLAYER, helicopterElapsed));
		engine->RegisterObjectProperty("jjPLAYER", "int specialMove", asOFFSET(jjPLAYER, specialMove));
		engine->RegisterObjectProperty("jjPLAYER", "int idle", asOFFSET(jjPLAYER, idle));
		engine->RegisterObjectMethod("jjPLAYER", "void suckerTube(int xSpeed, int ySpeed, bool center, bool noclip = false, bool trigSample = false)", JJ_METHOD(jjPLAYER, suckerTube));
		engine->RegisterObjectMethod("jjPLAYER", "void poleSpin(float xSpeed, float ySpeed, uint delay = 70)", JJ_METHOD(jjPLAYER, poleSpin));
		engine->RegisterObjectMethod("jjPLAYER", "void spring(float xSpeed, float ySpeed, bool keepZeroSpeeds, bool sample)", JJ_METHOD(jjPLAYER, spring));

		engine->RegisterObjectProperty("jjPLAYER", "const bool isLocal", asOFFSET(jjPLAYER, isLocal));
		engine->RegisterObjectProperty("jjPLAYER", "const bool isActive", asOFFSET(jjPLAYER, isActive));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_isConnecting() const", JJ_METHOD(jjPLAYER, get_isConnecting));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_isIdle() const", JJ_METHOD(jjPLAYER, get_isIdle));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_isOut() const", JJ_METHOD(jjPLAYER, get_isOut));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_isSpectating() const", JJ_METHOD(jjPLAYER, get_isSpectating));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_isInGame() const", JJ_METHOD(jjPLAYER, get_isInGame));

		engine->RegisterObjectMethod("jjPLAYER", "string get_name() const", JJ_METHOD(jjPLAYER, get_name));
		engine->RegisterObjectMethod("jjPLAYER", "string get_nameUnformatted() const", JJ_METHOD(jjPLAYER, get_nameUnformatted));
		engine->RegisterObjectMethod("jjPLAYER", "bool setName(const string &in name)", JJ_METHOD(jjPLAYER, setName));
		engine->RegisterObjectMethod("jjPLAYER", "int8 get_light() const", JJ_METHOD(jjPLAYER, get_light));
		engine->RegisterObjectMethod("jjPLAYER", "int8 set_light(int8)", JJ_METHOD(jjPLAYER, set_light));
		engine->RegisterObjectMethod("jjPLAYER", "uint32 get_fur() const", JJ_METHOD(jjPLAYER, get_fur));
		engine->RegisterObjectMethod("jjPLAYER", "uint32 set_fur(uint32)", JJ_METHOD(jjPLAYER, set_fur));
		engine->RegisterObjectMethod("jjPLAYER", "void furGet(uint8 &out a, uint8 &out b, uint8 &out c, uint8 &out d) const", JJ_METHOD(jjPLAYER, getFur));
		engine->RegisterObjectMethod("jjPLAYER", "void furSet(uint8 a, uint8 b, uint8 c, uint8 d)", JJ_METHOD(jjPLAYER, setFur));

		engine->RegisterObjectMethod("jjPLAYER", "bool get_noFire() const", JJ_METHOD(jjPLAYER, get_noFire));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_noFire(bool)", JJ_METHOD(jjPLAYER, set_noFire));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_antiGrav() const", JJ_METHOD(jjPLAYER, get_antiGrav));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_antiGrav(bool)", JJ_METHOD(jjPLAYER, set_antiGrav));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_invisibility() const", JJ_METHOD(jjPLAYER, get_invisibility));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_invisibility(bool)", JJ_METHOD(jjPLAYER, set_invisibility));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_noclipMode() const", JJ_METHOD(jjPLAYER, get_noclipMode));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_noclipMode(bool)", JJ_METHOD(jjPLAYER, set_noclipMode));
		engine->RegisterObjectMethod("jjPLAYER", "uint8 get_lighting() const", JJ_METHOD(jjPLAYER, get_lighting));
		engine->RegisterObjectMethod("jjPLAYER", "uint8 set_lighting(uint8)", JJ_METHOD(jjPLAYER, set_lighting));
		engine->RegisterObjectMethod("jjPLAYER", "uint8 resetLight()", JJ_METHOD(jjPLAYER, resetLight));

		engine->RegisterObjectMethod("jjPLAYER", "bool get_keyLeft() const", JJ_METHOD(jjPLAYER, get_playerKeyLeftPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_keyRight() const", JJ_METHOD(jjPLAYER, get_playerKeyRightPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_keyUp() const", JJ_METHOD(jjPLAYER, get_playerKeyUpPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_keyDown() const", JJ_METHOD(jjPLAYER, get_playerKeyDownPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_keyFire() const", JJ_METHOD(jjPLAYER, get_playerKeyFirePressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_keySelect() const", JJ_METHOD(jjPLAYER, get_playerKeySelectPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_keyJump() const", JJ_METHOD(jjPLAYER, get_playerKeyJumpPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_keyRun() const", JJ_METHOD(jjPLAYER, get_playerKeyRunPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_keyLeft(bool)", JJ_METHOD(jjPLAYER, set_playerKeyLeftPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_keyRight(bool)", JJ_METHOD(jjPLAYER, set_playerKeyRightPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_keyUp(bool)", JJ_METHOD(jjPLAYER, set_playerKeyUpPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_keyDown(bool)", JJ_METHOD(jjPLAYER, set_playerKeyDownPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_keyFire(bool)", JJ_METHOD(jjPLAYER, set_playerKeyFirePressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_keySelect(bool)", JJ_METHOD(jjPLAYER, set_playerKeySelectPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_keyJump(bool)", JJ_METHOD(jjPLAYER, set_playerKeyJumpPressed));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_keyRun(bool)", JJ_METHOD(jjPLAYER, set_playerKeyRunPressed));

		engine->RegisterObjectMethod("jjPLAYER", "bool get_powerup(uint8) const", JJ_METHOD(jjPLAYER, get_powerup));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_powerup(uint8, bool)", JJ_METHOD(jjPLAYER, set_powerup));
		engine->RegisterObjectMethod("jjPLAYER", "int get_ammo(uint8) const", JJ_METHOD(jjPLAYER, get_ammo));
		engine->RegisterObjectMethod("jjPLAYER", "int set_ammo(uint8, int)", JJ_METHOD(jjPLAYER, set_ammo));
		// Extended: the ammo limit (GetAmmoLimit()); scripts test for it with #if MAX_AMMUNITION
		engine->RegisterObjectMethod("jjPLAYER", "int get_max_ammunition(uint8) const", JJ_METHOD(jjPLAYER, get_max_ammunition));

		engine->RegisterObjectMethod("jjPLAYER", "bool offsetPosition(int xPixels, int yPixels)", JJ_METHOD(jjPLAYER, offsetPosition));
		engine->RegisterObjectMethod("jjPLAYER", "bool warpToTile(int xTile, int yTile, bool fast = false)", JJ_METHOD(jjPLAYER, warpToTile));
		engine->RegisterObjectMethod("jjPLAYER", "bool warpToID(uint8 warpID, bool fast = false)", JJ_METHOD(jjPLAYER, warpToID));

		engine->SetDefaultNamespace("CHAR");
		engine->RegisterEnum("Char");
		engine->RegisterEnumValue("Char", "JAZZ", mJAZZ);
		engine->RegisterEnumValue("Char", "SPAZ", mSPAZ);
		engine->RegisterEnumValue("Char", "LORI", mLORI);

		engine->RegisterEnumValue("Char", "BIRD", mBIRD);
		engine->RegisterEnumValue("Char", "BIRD2", mCHUCK);
		engine->RegisterEnumValue("Char", "FROG", mFROG);
		engine->SetDefaultNamespace("");

		engine->RegisterObjectMethod("jjPLAYER", "CHAR::Char morph(bool rabbitsOnly = false, bool morphEffect = true)", JJ_METHOD(jjPLAYER, morph));
		engine->RegisterObjectMethod("jjPLAYER", "CHAR::Char morphTo(CHAR::Char charNew, bool morphEffect = true)", JJ_METHOD(jjPLAYER, morphTo));
		engine->RegisterObjectMethod("jjPLAYER", "CHAR::Char revertMorph(bool morphEffect = true)", JJ_METHOD(jjPLAYER, revertMorph));
		engine->RegisterObjectMethod("jjPLAYER", "CHAR::Char get_charCurr() const", JJ_METHOD(jjPLAYER, get_charCurr));
		engine->RegisterObjectProperty("jjPLAYER", "CHAR::Char charOrig", asOFFSET(jjPLAYER, charOrig));

		engine->SetDefaultNamespace("TEAM");
		engine->RegisterEnum("Color");
		engine->RegisterEnumValue("Color", "NEUTRAL", -1);
		engine->RegisterEnumValue("Color", "BLUE", 0);
		engine->RegisterEnumValue("Color", "RED", 1);
		engine->RegisterEnumValue("Color", "GREEN", 2);
		engine->RegisterEnumValue("Color", "YELLOW", 3);
		engine->SetDefaultNamespace("");

		engine->SetDefaultNamespace("CHAT");
		engine->RegisterEnum("Type");
		engine->RegisterEnumValue("Type", "NORMAL", 0);
		engine->RegisterEnumValue("Type", "TEAMCHAT", 1);
		engine->RegisterEnumValue("Type", "WHISPER", 2);
		engine->RegisterEnumValue("Type", "ME", 3);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectProperty("jjPLAYER", "const TEAM::Color team", asOFFSET(jjPLAYER, team));

		engine->RegisterObjectMethod("jjPLAYER", "void kill()", JJ_METHOD(jjPLAYER, kill));
		engine->RegisterObjectMethod("jjPLAYER", "bool hurt(int8 damage = 1, bool forceHurt = false, jjPLAYER@ attacker = null)", JJ_METHOD(jjPLAYER, hurt));

		// TODO
		//engine->RegisterGlobalFunction("array<jjPLAYER@>@ jjPlayersWithClientID(int clientID)", asFUNCTION(getPlayersWithClientID), asCALL_CDECL);*/

		engine->SetDefaultNamespace("TIMER");
		engine->RegisterEnum("State");
		engine->RegisterEnumValue("State", "STOPPED", 0);
		engine->RegisterEnumValue("State", "STARTED", 1);
		engine->RegisterEnumValue("State", "PAUSED", 2);
		engine->SetDefaultNamespace("STRING");
		engine->RegisterEnum("Mode");
		engine->RegisterEnumValue("Mode", "NORMAL", 0);
		engine->RegisterEnumValue("Mode", "DARK", 1);
		engine->RegisterEnumValue("Mode", "RIGHTALIGN", 2);
		engine->RegisterEnumValue("Mode", "BOUNCE", 3);
		engine->RegisterEnumValue("Mode", "SPIN", 4);
		engine->RegisterEnumValue("Mode", "PALSHIFT", 5);
		engine->RegisterEnum("Size");
		engine->RegisterEnumValue("Size", "SMALL", 1);
		engine->RegisterEnumValue("Size", "MEDIUM", 0);
		engine->RegisterEnumValue("Size", "LARGE", 2);
		engine->SetDefaultNamespace("");

		engine->RegisterGlobalFunction("void jjAlert(const ::string &in text, bool sendToAll = false, STRING::Size size = STRING::SMALL)", JJ_FN(jjAlert));
		engine->RegisterGlobalFunction("void jjPrint(const ::string &in text, bool timestamp = false)", JJ_FN(jjPrint));
		engine->RegisterGlobalFunction("void jjDebug(const ::string &in text, bool timestamp = false)", JJ_FN(jjDebug));
		engine->RegisterGlobalFunction("void jjChat(const ::string &in text, bool teamchat = false)", JJ_FN(jjChat));
		engine->RegisterGlobalFunction("void jjConsole(const ::string &in text, bool sendToAll = false)", JJ_FN(jjConsole));
		engine->RegisterGlobalFunction("void jjSpy(const ::string &in text)", JJ_FN(jjSpy));

		engine->RegisterObjectMethod("jjPLAYER", "TIMER::State get_timerState() const", JJ_METHOD(jjPLAYER, get_timerState));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_timerPersists() const", JJ_METHOD(jjPLAYER, get_timerPersists));
		engine->RegisterObjectMethod("jjPLAYER", "bool set_timerPersists(bool)", JJ_METHOD(jjPLAYER, set_timerPersists));
		engine->RegisterObjectMethod("jjPLAYER", "TIMER::State timerStart(int ticks, bool startPaused = false)", JJ_METHOD(jjPLAYER, timerStart));
		engine->RegisterObjectMethod("jjPLAYER", "TIMER::State timerPause()", JJ_METHOD(jjPLAYER, timerPause));
		engine->RegisterObjectMethod("jjPLAYER", "TIMER::State timerResume()", JJ_METHOD(jjPLAYER, timerResume));
		engine->RegisterObjectMethod("jjPLAYER", "TIMER::State timerStop()", JJ_METHOD(jjPLAYER, timerStop));
		engine->RegisterObjectMethod("jjPLAYER", "int get_timerTime() const", JJ_METHOD(jjPLAYER, get_timerTime));
		engine->RegisterObjectMethod("jjPLAYER", "int set_timerTime(int)", JJ_METHOD(jjPLAYER, set_timerTime));
		engine->RegisterObjectMethod("jjPLAYER", "void timerFunction(const string functionName)", JJ_METHOD(jjPLAYER, timerFunction));
		engine->RegisterFuncdef("void jjVOIDFUNC()");
		// Extended: handles of counted types are `@+` (AngelScript releases the argument after the call): the C++
		// side borrows them and takes a reference of its own when it keeps one. As `@` they were never released.
		engine->RegisterObjectMethod("jjPLAYER", "void timerFunction(jjVOIDFUNC@+ function)", JJ_METHOD(jjPLAYER, timerFunctionPtr));
		engine->RegisterFuncdef("void jjVOIDFUNCPLAYER(jjPLAYER@)");
		engine->RegisterObjectMethod("jjPLAYER", "void timerFunction(jjVOIDFUNCPLAYER@+ function)", JJ_METHOD(jjPLAYER, timerFunctionFuncPtr));

		engine->RegisterObjectMethod("jjPLAYER", "bool activateBoss(bool activate = true)", JJ_METHOD(jjPLAYER, activateBoss));
		engine->RegisterObjectMethod("jjPLAYER", "bool limitXScroll(uint16 left, uint16 width)", JJ_METHOD(jjPLAYER, limitXScroll));
		engine->RegisterObjectMethod("jjPLAYER", "void cameraFreeze(float xPixel, float yPixel, bool centered, bool instant)", JJ_METHOD(jjPLAYER, cameraFreezeFF));
		engine->RegisterObjectMethod("jjPLAYER", "void cameraFreeze(bool xUnfreeze, float yPixel, bool centered, bool instant)", JJ_METHOD(jjPLAYER, cameraFreezeBF));
		engine->RegisterObjectMethod("jjPLAYER", "void cameraFreeze(float xPixel, bool yUnfreeze, bool centered, bool instant)", JJ_METHOD(jjPLAYER, cameraFreezeFB));
		engine->RegisterObjectMethod("jjPLAYER", "void cameraFreeze(bool xUnfreeze, bool yUnfreeze, bool centered, bool instant)", JJ_METHOD(jjPLAYER, cameraFreezeBB));
		engine->RegisterObjectMethod("jjPLAYER", "void cameraUnfreeze(bool instant = true)", JJ_METHOD(jjPLAYER, cameraUnfreeze));
		engine->RegisterObjectMethod("jjPLAYER", "void showText(string &in text, STRING::Size size = STRING::SMALL)", JJ_METHOD(jjPLAYER, showText));
		engine->RegisterObjectMethod("jjPLAYER", "void showText(uint textID, uint offset, STRING::Size size = STRING::SMALL)", JJ_METHOD(jjPLAYER, showTextByID));

		engine->SetDefaultNamespace("FLIGHT");
		engine->RegisterEnum("Mode");
		engine->RegisterEnumValue("Mode", "NONE", 0);
		engine->RegisterEnumValue("Mode", "FLYCARROT", 1);
		engine->RegisterEnumValue("Mode", "AIRBOARD", -1);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectMethod("jjPLAYER", "FLIGHT::Mode get_fly() const", JJ_METHOD(jjPLAYER, get_fly));
		engine->RegisterObjectMethod("jjPLAYER", "FLIGHT::Mode set_fly(FLIGHT::Mode)", JJ_METHOD(jjPLAYER, set_fly));

		engine->SetDefaultNamespace("DIRECTION");
		engine->RegisterEnum("Dir");
		engine->RegisterEnumValue("Dir", "RIGHT", dirRIGHT);
		engine->RegisterEnumValue("Dir", "LEFT", dirLEFT);
		engine->RegisterEnumValue("Dir", "UP", dirUP);
		engine->RegisterEnumValue("Dir", "CURRENT", dirCURRENT);
		engine->SetDefaultNamespace("");

		engine->RegisterObjectMethod("jjPLAYER", "int fireBullet(uint8 gun = 0, bool depleteAmmo = true, bool requireAmmo = true, DIRECTION::Dir direction = DIRECTION::CURRENT)", JJ_METHOD(jjPLAYER, fireBulletDirection));
		engine->RegisterObjectMethod("jjPLAYER", "int fireBullet(uint8 gun, bool depleteAmmo, bool requireAmmo, float angle)", JJ_METHOD(jjPLAYER, fireBulletAngle));

		engine->RegisterObjectProperty("jjPLAYER", "const int subscreenX", asOFFSET(jjPLAYER, subscreenX));
		engine->RegisterObjectProperty("jjPLAYER", "const int subscreenY", asOFFSET(jjPLAYER, subscreenY));
		engine->RegisterObjectMethod("jjPLAYER", "float get_cameraX() const", JJ_METHOD(jjPLAYER, get_cameraX));
		engine->RegisterObjectMethod("jjPLAYER", "float get_cameraY() const", JJ_METHOD(jjPLAYER, get_cameraY));

		engine->RegisterObjectMethod("jjPLAYER", "int get_deaths() const", JJ_METHOD(jjPLAYER, get_deaths));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_isJailed() const", JJ_METHOD(jjPLAYER, get_isJailed));
		engine->RegisterObjectMethod("jjPLAYER", "bool get_isZombie() const", JJ_METHOD(jjPLAYER, get_isZombie));
		engine->RegisterObjectMethod("jjPLAYER", "int get_lrsLives() const", JJ_METHOD(jjPLAYER, get_lrsLives));
		engine->RegisterObjectMethod("jjPLAYER", "int get_roasts() const", JJ_METHOD(jjPLAYER, get_roasts));
		engine->RegisterObjectMethod("jjPLAYER", "int get_laps() const", JJ_METHOD(jjPLAYER, get_laps));
		engine->RegisterObjectMethod("jjPLAYER", "int get_lapTimeCurrent() const", JJ_METHOD(jjPLAYER, get_lapTimeCurrent));
		engine->RegisterObjectMethod("jjPLAYER", "int get_lapTimes(uint) const", JJ_METHOD(jjPLAYER, get_lapTimes));
		engine->RegisterObjectMethod("jjPLAYER", "int get_lapTimeBest() const", JJ_METHOD(jjPLAYER, get_lapTimeBest));

		engine->RegisterObjectMethod("jjPLAYER", "bool get_isAdmin() const", JJ_METHOD(jjPLAYER, get_isAdmin));
		engine->RegisterObjectMethod("jjPLAYER", "bool hasPrivilege(const string &in privilege, uint moduleID = ::jjScriptModuleID) const", JJ_METHOD(jjPLAYER, hasPrivilege));

		engine->RegisterGlobalProperty("const bool jjLowDetail", &parLowDetail);
		engine->RegisterGlobalProperty("const int jjColorDepth", &colorDepth);
		engine->RegisterGlobalProperty("const int jjResolutionMaxWidth", &checkedMaxSubVideoWidth);
		engine->RegisterGlobalProperty("const int jjResolutionMaxHeight", &checkedMaxSubVideoHeight);
		engine->RegisterGlobalProperty("const int jjResolutionWidth", &realVideoW);
		engine->RegisterGlobalProperty("const int jjResolutionHeight", &realVideoH);
		engine->RegisterGlobalProperty("const int jjSubscreenWidth", &subVideoW);
		engine->RegisterGlobalProperty("const int jjSubscreenHeight", &subVideoH);
		engine->RegisterGlobalFunction("int get_jjBorderWidth()", JJ_FN(getBorderWidth));
		engine->RegisterGlobalFunction("int get_jjBorderHeight()", JJ_FN(getBorderHeight));
		engine->RegisterGlobalFunction("bool get_jjVerticalSplitscreen()", JJ_FN(getSplitscreenType));
		engine->RegisterGlobalFunction("bool set_jjVerticalSplitscreen(bool)", JJ_FN(setSplitscreenType));

		// TODO
		engine->RegisterGlobalProperty("const bool jjAllowsFireball", &checkedFireball);
		engine->RegisterGlobalProperty("const bool jjAllowsMouseAim", &checkedAllowMouseAim);
		engine->RegisterGlobalProperty("const bool jjAllowsReady", &checkedAllowReady);
		engine->RegisterGlobalProperty("const bool jjAllowsWalljump", &checkedAllowWalljump);
		engine->RegisterGlobalProperty("const bool jjAlwaysRunning", &alwaysRunning);
		engine->RegisterGlobalProperty("const bool jjFriendlyFire", &checkedFriendlyFire);
		engine->RegisterGlobalProperty("const bool jjMouseAim", &mouseAim);
		engine->RegisterGlobalProperty("const bool jjNoBlink", &checkedNoBlink);
		engine->RegisterGlobalProperty("const bool jjNoMovement", &checkedNoMovement);
		engine->RegisterGlobalProperty("const bool jjQuirks", &testQuirksMode);
		engine->RegisterGlobalProperty("const bool jjShowMaxHealth", &showEmptyHearts);
		engine->RegisterGlobalProperty("const bool jjStrongPowerups", &checkedStrongPowerups);

		engine->RegisterGlobalProperty("const int jjMaxScore", &maxScore);
		engine->RegisterGlobalFunction("int get_jjTeamScore(TEAM::Color)", JJ_FN(get_teamScore));
		engine->RegisterGlobalFunction("int get_jjMaxHealth()", JJ_FN(GetMaxHealth));
		engine->RegisterGlobalFunction("int get_jjStartHealth()", JJ_FN(GetStartHealth));

		engine->RegisterGlobalProperty("const bool jjDoZombiesAlreadyExist", &doZombiesAlreadyExist);
		engine->RegisterGlobalFunction("jjPLAYER@ get_jjBottomFeeder()", JJ_FN(get_bottomFeeder));
		engine->RegisterGlobalFunction("jjPLAYER@ get_jjTokenOwner()", JJ_FN(get_tokenOwner));

		engine->RegisterGlobalFunction("float get_jjLayerXOffset(uint8)", JJ_FN(get_layerXOffset));
		engine->RegisterGlobalFunction("float set_jjLayerXOffset(uint8, float)", JJ_FN(set_layerXOffset));
		engine->RegisterGlobalFunction("float get_jjLayerYOffset(uint8)", JJ_FN(get_layerYOffset));
		engine->RegisterGlobalFunction("float set_jjLayerYOffset(uint8, float)", JJ_FN(set_layerYOffset));
		engine->RegisterGlobalFunction("int get_jjLayerWidth(uint8)", JJ_FN(get_layerWidth));
		engine->RegisterGlobalFunction("int get_jjLayerWidthReal(uint8)", JJ_FN(get_layerRealWidth));
		engine->RegisterGlobalFunction("int get_jjLayerWidthRounded(uint8)", JJ_FN(get_layerRoundedWidth));
		engine->RegisterGlobalFunction("int get_jjLayerHeight(uint8)", JJ_FN(get_layerHeight));
		engine->RegisterGlobalFunction("float get_jjLayerXSpeed(uint8)", JJ_FN(get_layerXSpeed));
		engine->RegisterGlobalFunction("float set_jjLayerXSpeed(uint8, float)", JJ_FN(set_layerXSpeed));
		engine->RegisterGlobalFunction("float get_jjLayerYSpeed(uint8)", JJ_FN(get_layerYSpeed));
		engine->RegisterGlobalFunction("float set_jjLayerYSpeed(uint8, float)", JJ_FN(set_layerYSpeed));
		engine->RegisterGlobalFunction("float get_jjLayerXAutoSpeed(uint8)", JJ_FN(get_layerXAutoSpeed));
		engine->RegisterGlobalFunction("float set_jjLayerXAutoSpeed(uint8, float)", JJ_FN(set_layerXAutoSpeed));
		engine->RegisterGlobalFunction("float get_jjLayerYAutoSpeed(uint8)", JJ_FN(get_layerYAutoSpeed));
		engine->RegisterGlobalFunction("float set_jjLayerYAutoSpeed(uint8, float)", JJ_FN(set_layerYAutoSpeed));
		engine->RegisterGlobalFunction("bool get_jjLayerHasTiles(uint8)", JJ_FN(get_layerHasTiles));
		engine->RegisterGlobalFunction("bool set_jjLayerHasTiles(uint8, bool)", JJ_FN(set_layerHasTiles));
		engine->RegisterGlobalFunction("bool get_jjLayerTileHeight(uint8)", JJ_FN(get_layerTileHeight));
		engine->RegisterGlobalFunction("bool set_jjLayerTileHeight(uint8, bool)", JJ_FN(set_layerTileHeight));
		engine->RegisterGlobalFunction("bool get_jjLayerTileWidth(uint8)", JJ_FN(get_layerTileWidth));
		engine->RegisterGlobalFunction("bool set_jjLayerTileWidth(uint8, bool)", JJ_FN(set_layerTileWidth));
		engine->RegisterGlobalFunction("bool get_jjLayerLimitVisibleRegion(uint8)", JJ_FN(get_layerLimitVisibleRegion));
		engine->RegisterGlobalFunction("bool set_jjLayerLimitVisibleRegion(uint8, bool)", JJ_FN(set_layerLimitVisibleRegion));

		engine->RegisterGlobalFunction("void jjSetLayerXSpeed(uint8 layerID, float newspeed, bool newSpeedIsAnAutoSpeed)", JJ_FN(setLayerXSpeedSeamlessly));
		engine->RegisterGlobalFunction("void jjSetLayerYSpeed(uint8 layerID, float newspeed, bool newSpeedIsAnAutoSpeed)", JJ_FN(setLayerYSpeedSeamlessly));

		engine->RegisterObjectType("jjPALCOLOR", sizeof(jjPALCOLOR), asOBJ_VALUE | asOBJ_POD | asGetTypeTraits<jjPALCOLOR>() | asOBJ_APP_CLASS_ALLINTS);	// Extended: ALLINTS lets x64 System V pass it by value
		engine->RegisterObjectBehaviour("jjPALCOLOR", asBEHAVE_CONSTRUCT, "void f()", JJ_OBJLAST(jjPALCOLOR::Create));
		engine->RegisterObjectBehaviour("jjPALCOLOR", asBEHAVE_CONSTRUCT, "void f(uint8 red, uint8 green, uint8 blue)", JJ_OBJLAST(jjPALCOLOR::CreateFromRgb));
		engine->RegisterObjectProperty("jjPALCOLOR", "uint8 red", asOFFSET(jjPALCOLOR, red));
		engine->RegisterObjectProperty("jjPALCOLOR", "uint8 green", asOFFSET(jjPALCOLOR, green));
		engine->RegisterObjectProperty("jjPALCOLOR", "uint8 blue", asOFFSET(jjPALCOLOR, blue));
		engine->RegisterObjectMethod("jjPALCOLOR", "jjPALCOLOR& opAssign(const jjPALCOLOR &in)", JJ_METHODPR(jjPALCOLOR, operator=, (const jjPALCOLOR&), jjPALCOLOR&));
		engine->RegisterObjectMethod("jjPALCOLOR", "bool opEquals(const jjPALCOLOR &in) const", JJ_METHOD(jjPALCOLOR, operator==));
		engine->RegisterObjectMethod("jjPALCOLOR", "uint8 getHue() const", JJ_METHOD(jjPALCOLOR, getHue));
		engine->RegisterObjectMethod("jjPALCOLOR", "uint8 getSat() const", JJ_METHOD(jjPALCOLOR, getSat));
		engine->RegisterObjectMethod("jjPALCOLOR", "uint8 getLight() const", JJ_METHOD(jjPALCOLOR, getLight));
		engine->RegisterObjectMethod("jjPALCOLOR", "void setHSL(int hue, uint8 sat, uint8 light)", JJ_METHOD(jjPALCOLOR, setHSL));
		engine->SetDefaultNamespace("COLOR");
		engine->RegisterEnum("Component");
		engine->RegisterEnumValue("Component", "RED", 0);
		engine->RegisterEnumValue("Component", "GREEN", 1);
		engine->RegisterEnumValue("Component", "BLUE", 2);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectMethod("jjPALCOLOR", "void swizzle(COLOR::Component red, COLOR::Component green, COLOR::Component blue)", JJ_METHOD(jjPALCOLOR, swizzle));

		engine->RegisterObjectType("jjPAL", sizeof(jjPAL), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjPAL", asBEHAVE_FACTORY, "jjPAL@ f()", JJ_FN(jjPAL::Create));
		engine->RegisterObjectBehaviour("jjPAL", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjPAL, AddRef));
		engine->RegisterObjectBehaviour("jjPAL", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjPAL, Release));
		engine->RegisterGlobalProperty("jjPAL jjPalette", &jjPalette);
		engine->RegisterGlobalProperty("const jjPAL jjBackupPalette", &jjBackupPalette);
		engine->RegisterObjectMethod("jjPAL", "jjPAL& opAssign(const jjPAL &in)", JJ_METHOD(jjPAL, operator=));
		engine->RegisterObjectMethod("jjPAL", "bool opEquals(const jjPAL &in) const", JJ_METHOD(jjPAL, operator==));
		engine->RegisterObjectMethod("jjPAL", "jjPALCOLOR& get_color(uint8)", JJ_METHOD(jjPAL, getColor));
		engine->RegisterObjectMethod("jjPAL", "const jjPALCOLOR& get_color(uint8) const", JJ_METHOD(jjPAL, getConstColor));
		engine->RegisterObjectMethod("jjPAL", "jjPALCOLOR& set_color(uint8, const jjPALCOLOR &in)", JJ_METHOD(jjPAL, setColorEntry));
		engine->RegisterObjectMethod("jjPAL", "void reset()", JJ_METHOD(jjPAL, reset));
		engine->RegisterObjectMethod("jjPAL", "void apply() const", JJ_METHOD(jjPAL, apply));
		engine->RegisterObjectMethod("jjPAL", "bool load(string &in filename)", JJ_METHOD(jjPAL, load));
		engine->RegisterObjectMethod("jjPAL", "void fill(uint8 red, uint8 green, uint8 blue, float opacity)", JJ_METHOD(jjPAL, fill));
		engine->RegisterObjectMethod("jjPAL", "void fill(uint8 red, uint8 green, uint8 blue, uint8 start = 1, uint8 length = 254, float opacity = 1.0)", JJ_METHOD(jjPAL, fillTint));
		engine->RegisterObjectMethod("jjPAL", "void fill(jjPALCOLOR color, float opacity)", JJ_METHOD(jjPAL, fillFromColor));
		engine->RegisterObjectMethod("jjPAL", "void fill(jjPALCOLOR color, uint8 start = 1, uint8 length = 254, float opacity = 1.0)", JJ_METHOD(jjPAL, fillTintFromColor));
		engine->RegisterObjectMethod("jjPAL", "void gradient(uint8 red1, uint8 green1, uint8 blue1, uint8 red2, uint8 green2, uint8 blue2, uint8 start = 176, uint8 length = 32, float opacity = 1.0, bool inclusive = false)", JJ_METHOD(jjPAL, gradient));
		engine->RegisterObjectMethod("jjPAL", "void gradient(jjPALCOLOR color1, jjPALCOLOR color2, uint8 start = 176, uint8 length = 32, float opacity = 1.0, bool inclusive = false)", JJ_METHOD(jjPAL, gradientFromColor));
		engine->RegisterObjectMethod("jjPAL", "void copyFrom(uint8 start, uint8 length, uint8 start2, const jjPAL &in source, float opacity = 1.0)", JJ_METHOD(jjPAL, copyFrom));
		engine->RegisterObjectMethod("jjPAL", "uint8 findNearestColor(jjPALCOLOR color) const", JJ_METHOD(jjPAL, findNearestColor));

		// Extended: the picture formats a script may save to besides JJ2+'s own (jjANIMATION: GIF, jjPIXELMAP: PNG)
		engine->SetDefaultNamespace("IMAGE");
		engine->RegisterEnum("Format");
		engine->RegisterEnumValue("Format", "GIF", 0);
		engine->RegisterEnumValue("Format", "PNG", 1);
		engine->RegisterEnumValue("Format", "WEBP", 2);

		engine->SetDefaultNamespace("SPRITE");
		engine->RegisterEnum("Mode");
		engine->RegisterEnumValue("Mode", "NORMAL", spriteType_NORMAL);
		engine->RegisterEnumValue("Mode", "TRANSLUCENT", spriteType_TRANSLUCENT);
		engine->RegisterEnumValue("Mode", "TINTED", spriteType_TINTED);
		engine->RegisterEnumValue("Mode", "GEM", spriteType_GEM);
		engine->RegisterEnumValue("Mode", "INVISIBLE", spriteType_INVISIBLE);
		engine->RegisterEnumValue("Mode", "SINGLECOLOR", spriteType_SINGLECOLOR);
		engine->RegisterEnumValue("Mode", "RESIZED", spriteType_RESIZED);
		engine->RegisterEnumValue("Mode", "NEONGLOW", spriteType_NEONGLOW);
		engine->RegisterEnumValue("Mode", "FROZEN", spriteType_FROZEN);
		engine->RegisterEnumValue("Mode", "PLAYER", spriteType_PLAYER);
		engine->RegisterEnumValue("Mode", "PALSHIFT", spriteType_PALSHIFT);
		engine->RegisterEnumValue("Mode", "SHADOW", spriteType_SHADOW);
		engine->RegisterEnumValue("Mode", "SINGLEHUE", spriteType_SINGLEHUE);
		engine->RegisterEnumValue("Mode", "BRIGHTNESS", spriteType_BRIGHTNESS);
		engine->RegisterEnumValue("Mode", "TRANSLUCENTCOLOR", spriteType_TRANSLUCENTCOLOR);
		engine->RegisterEnumValue("Mode", "TRANSLUCENTPLAYER", spriteType_TRANSLUCENTPLAYER);
		engine->RegisterEnumValue("Mode", "TRANSLUCENTPALSHIFT", spriteType_TRANSLUCENTPALSHIFT);
		engine->RegisterEnumValue("Mode", "TRANSLUCENTSINGLEHUE", spriteType_TRANSLUCENTSINGLEHUE);
		engine->RegisterEnumValue("Mode", "ALPHAMAP", spriteType_ALPHAMAP);
		engine->RegisterEnumValue("Mode", "MENUPLAYER", spriteType_MENUPLAYER);
		engine->RegisterEnumValue("Mode", "BLEND_NORMAL", spriteType_BLENDNORMAL);
		engine->RegisterEnumValue("Mode", "BLEND_DARKEN", spriteType_BLENDDARKEN);
		engine->RegisterEnumValue("Mode", "BLEND_LIGHTEN", spriteType_BLENDLIGHTEN);
		engine->RegisterEnumValue("Mode", "BLEND_HUE", spriteType_BLENDHUE);
		engine->RegisterEnumValue("Mode", "BLEND_SATURATION", spriteType_BLENDSATURATION);
		engine->RegisterEnumValue("Mode", "BLEND_COLOR", spriteType_BLENDCOLOR);
		engine->RegisterEnumValue("Mode", "BLEND_LUMINANCE", spriteType_BLENDLUMINANCE);
		engine->RegisterEnumValue("Mode", "BLEND_MULTIPLY", spriteType_BLENDMULTIPLY);
		engine->RegisterEnumValue("Mode", "BLEND_SCREEN", spriteType_BLENDSCREEN);
		engine->RegisterEnumValue("Mode", "BLEND_DISSOLVE", spriteType_BLENDDISSOLVE);
		engine->RegisterEnumValue("Mode", "BLEND_OVERLAY", spriteType_BLENDOVERLAY);
		engine->RegisterEnumValue("Mode", "BLEND_HARDLIGHT", spriteType_BLENDHARDLIGHT);
		engine->RegisterEnumValue("Mode", "BLEND_SOFTLIGHT", spriteType_BLENDSOFTLIGHT);
		engine->RegisterEnumValue("Mode", "BLEND_DIFFERENCE", spriteType_BLENDDIFFERENCE);
		engine->RegisterEnumValue("Mode", "BLEND_DODGE", spriteType_BLENDDODGE);
		engine->RegisterEnumValue("Mode", "BLEND_BURN", spriteType_BLENDBURN);
		engine->RegisterEnumValue("Mode", "BLEND_EXCLUSION", spriteType_BLENDEXCLUSION);
		engine->RegisterEnumValue("Mode", "TRANSLUCENTTILE", spriteType_TRANSLUCENTTILE);
		engine->RegisterEnumValue("Mode", "CHROMAKEY", spriteType_CHROMAKEY);
		engine->RegisterEnumValue("Mode", "MAPPING", spriteType_MAPPING);
		engine->RegisterEnumValue("Mode", "TRANSLUCENTMAPPING", spriteType_TRANSLUCENTMAPPING);
		engine->RegisterEnum("Direction");
		engine->RegisterEnumValue("Direction", "FLIPNONE", 0x00);
		engine->RegisterEnumValue("Direction", "FLIPH", 0xFF - 0x100);
		engine->RegisterEnumValue("Direction", "FLIPV", 0x40);
		engine->RegisterEnumValue("Direction", "FLIPHV", 0xBF - 0x100);
		engine->SetDefaultNamespace("TILE");
		engine->RegisterEnum("Quadrant");
		engine->RegisterEnumValue("Quadrant", "TOPLEFT", 0);
		engine->RegisterEnumValue("Quadrant", "TOPRIGHT", 1);
		engine->RegisterEnumValue("Quadrant", "BOTTOMLEFT", 2);
		engine->RegisterEnumValue("Quadrant", "BOTTOMRIGHT", 3);
		engine->RegisterEnumValue("Quadrant", "ALLQUADRANTS", 4);
		engine->RegisterEnum("Flags");
		engine->RegisterEnumValue("Flags", "RAWRANGE", FLAG_HFLIPPED_TILE - 1);
		engine->RegisterEnumValue("Flags", "HFLIPPED", FLAG_HFLIPPED_TILE);
		engine->RegisterEnumValue("Flags", "VFLIPPED", FLAG_VFLIPPED_TILE);
		engine->RegisterEnumValue("Flags", "ANIMATED", FLAG_ANIMATED_TILE);
		engine->SetDefaultNamespace("");

		// TODO
		engine->RegisterObjectMethod("jjPLAYER", "SPRITE::Mode get_spriteMode() const", JJ_METHOD(jjPLAYER, get_spriteMode));
		engine->RegisterObjectMethod("jjPLAYER", "SPRITE::Mode set_spriteMode(SPRITE::Mode)", JJ_METHOD(jjPLAYER, set_spriteMode));
		engine->RegisterObjectMethod("jjPLAYER", "uint8 get_spriteParam() const", JJ_METHOD(jjPLAYER, get_spriteParam));
		engine->RegisterObjectMethod("jjPLAYER", "uint8 set_spriteParam(uint8)", JJ_METHOD(jjPLAYER, set_spriteParam));

		engine->RegisterGlobalFunction("void jjSpriteModeSetMapping(uint8 index, const array<uint8> &in indexMapping, const jjPAL &in rgbMapping)", JJ_FN(setSpriteModeMapping));
		engine->RegisterGlobalFunction("void jjSpriteModeSetMapping(uint8 index, const array<uint8> &in indexMapping)", JJ_FN(setSpriteModeMappingDynamic));
		engine->RegisterGlobalFunction("bool jjSpriteModeIsMappingUsed(uint8 index)", JJ_FN(isSpriteModeMappingUsed));
		engine->RegisterGlobalFunction("int jjSpriteModeFirstFreeMapping()", JJ_FN(firstFreeSpriteModeMapping));
		engine->RegisterGlobalFunction("array<uint8>@ jjSpriteModeGetIndexMapping(uint8 index)", JJ_FN(getSpriteModeIndexMapping));
		engine->RegisterGlobalFunction("jjPAL@ jjSpriteModeGetColorMapping(uint8 index)", JJ_FN(getSpriteModeColorMapping));

		engine->RegisterObjectType("jjTEXTAPPEARANCE", sizeof(jjTEXTAPPEARANCE), asOBJ_VALUE | asOBJ_POD);
		engine->RegisterObjectBehaviour("jjTEXTAPPEARANCE", asBEHAVE_CONSTRUCT, "void f()", JJ_OBJLAST(jjTEXTAPPEARANCE::constructor));
		engine->RegisterObjectBehaviour("jjTEXTAPPEARANCE", asBEHAVE_CONSTRUCT, "void f(STRING::Mode mode)", JJ_OBJLAST(jjTEXTAPPEARANCE::constructorMode));
		engine->RegisterObjectMethod("jjTEXTAPPEARANCE", "jjTEXTAPPEARANCE& opAssign(STRING::Mode)", JJ_METHODPR(jjTEXTAPPEARANCE, operator=, (uint32_t), jjTEXTAPPEARANCE&));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "int xAmp", asOFFSET(jjTEXTAPPEARANCE, xAmp));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "int yAmp", asOFFSET(jjTEXTAPPEARANCE, yAmp));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "int spacing", asOFFSET(jjTEXTAPPEARANCE, spacing));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "bool monospace", asOFFSET(jjTEXTAPPEARANCE, monospace));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "bool skipInitialHash", asOFFSET(jjTEXTAPPEARANCE, skipInitialHash));
		engine->SetDefaultNamespace("STRING");
		engine->RegisterEnum("SignTreatment");
		engine->RegisterEnumValue("SignTreatment", "HIDESIGN", jjTEXTAPPEARANCE::ch_HIDE);
		engine->RegisterEnumValue("SignTreatment", "DISPLAYSIGN", jjTEXTAPPEARANCE::ch_DISPLAY);
		engine->RegisterEnumValue("SignTreatment", "SPECIALSIGN", jjTEXTAPPEARANCE::ch_SPECIAL);
		engine->RegisterEnum("Alignment");
		engine->RegisterEnumValue("Alignment", "DEFAULT", jjTEXTAPPEARANCE::align_DEFAULT);
		engine->RegisterEnumValue("Alignment", "LEFT", jjTEXTAPPEARANCE::align_LEFT);
		engine->RegisterEnumValue("Alignment", "CENTER", jjTEXTAPPEARANCE::align_CENTER);
		engine->RegisterEnumValue("Alignment", "RIGHT", jjTEXTAPPEARANCE::align_RIGHT);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "STRING::SignTreatment at", asOFFSET(jjTEXTAPPEARANCE, at));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "STRING::SignTreatment caret", asOFFSET(jjTEXTAPPEARANCE, caret));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "STRING::SignTreatment hash", asOFFSET(jjTEXTAPPEARANCE, hash));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "STRING::SignTreatment newline", asOFFSET(jjTEXTAPPEARANCE, newline));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "STRING::SignTreatment pipe", asOFFSET(jjTEXTAPPEARANCE, pipe));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "STRING::SignTreatment section", asOFFSET(jjTEXTAPPEARANCE, section));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "STRING::SignTreatment tilde", asOFFSET(jjTEXTAPPEARANCE, tilde));
		engine->RegisterObjectProperty("jjTEXTAPPEARANCE", "STRING::Alignment align", asOFFSET(jjTEXTAPPEARANCE, align));

		engine->RegisterObjectType("jjCANVAS", sizeof(jjCANVAS), asOBJ_REF | asOBJ_NOCOUNT);
		engine->RegisterObjectMethod("jjCANVAS", "void drawPixel(int xPixel, int yPixel, uint8 color, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawPixel));
		engine->RegisterObjectMethod("jjCANVAS", "void drawRectangle(int xPixel, int yPixel, int width, int height, uint8 color, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawRectangle));
		engine->RegisterObjectMethod("jjCANVAS", "void drawSprite(int xPixel, int yPixel, int setID, uint8 animation, uint8 frame, int8 direction = 0, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawSprite));
		engine->RegisterObjectMethod("jjCANVAS", "void drawSpriteFromCurFrame(int xPixel, int yPixel, uint sprite, int8 direction = 0, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawCurFrameSprite));
		engine->RegisterObjectMethod("jjCANVAS", "void drawResizedSprite(int xPixel, int yPixel, int setID, uint8 animation, uint8 frame, float xScale, float yScale, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawResizedSprite));
		engine->RegisterObjectMethod("jjCANVAS", "void drawResizedSpriteFromCurFrame(int xPixel, int yPixel, uint sprite, float xScale, float yScale, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawResizedCurFrameSprite));
		engine->RegisterObjectMethod("jjCANVAS", "void drawRotatedSprite(int xPixel, int yPixel, int setID, uint8 animation, uint8 frame, int angle, float xScale = 1, float yScale = 1, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawTransformedSprite));
		engine->RegisterObjectMethod("jjCANVAS", "void drawRotatedSpriteFromCurFrame(int xPixel, int yPixel, uint sprite, int angle, float xScale = 1, float yScale = 1, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawTransformedCurFrameSprite));
		engine->RegisterObjectMethod("jjCANVAS", "void drawSwingingVineSpriteFromCurFrame(int xPixel, int yPixel, uint sprite, int length, int curvature, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawSwingingVine));

		engine->RegisterObjectMethod("jjCANVAS", "void drawTile(int xPixel, int yPixel, uint16 tile, TILE::Quadrant tileQuadrant = TILE::ALLQUADRANTS)", JJ_METHOD(jjCANVAS, ExternalDrawTile));
		engine->RegisterObjectMethod("jjCANVAS", "void drawString(int xPixel, int yPixel, const ::string &in text, STRING::Size size = STRING::SMALL, STRING::Mode mode = STRING::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, DrawTextBasicSize));
		engine->RegisterObjectMethod("jjCANVAS", "void drawString(int xPixel, int yPixel, const ::string &in text, STRING::Size size, const jjTEXTAPPEARANCE &in appearance, uint8 param1 = 0, SPRITE::Mode spriteMode = SPRITE::PALSHIFT, uint8 param2 = 0)", JJ_METHOD(jjCANVAS, DrawTextExtSize));

		engine->RegisterGlobalFunction("void jjDrawPixel(float xPixel, float yPixel, uint8 color, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawPixel));
		engine->RegisterGlobalFunction("void jjDrawRectangle(float xPixel, float yPixel, int width, int height, uint8 color, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawRectangle));
		engine->RegisterGlobalFunction("void jjDrawSprite(float xPixel, float yPixel, int setID, uint8 animation, uint8 frame, int8 direction = 0, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawSprite));
		engine->RegisterGlobalFunction("void jjDrawSpriteFromCurFrame(float xPixel, float yPixel, uint sprite, int8 direction = 0, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawSpriteFromCurFrame));
		engine->RegisterGlobalFunction("void jjDrawResizedSprite(float xPixel, float yPixel, int setID, uint8 animation, uint8 frame, float xScale, float yScale, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawResizedSprite));
		engine->RegisterGlobalFunction("void jjDrawResizedSpriteFromCurFrame(float xPixel, float yPixel, uint sprite, float xScale, float yScale, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawResizedSpriteFromCurFrame));
		engine->RegisterGlobalFunction("void jjDrawRotatedSprite(float xPixel, float yPixel, int setID, uint8 animation, uint8 frame, int angle, float xScale = 1, float yScale = 1, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawRotatedSprite));
		engine->RegisterGlobalFunction("void jjDrawRotatedSpriteFromCurFrame(float xPixel, float yPixel, uint sprite, int angle, float xScale = 1, float yScale = 1, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawRotatedSpriteFromCurFrame));

		engine->RegisterGlobalFunction("void jjDrawSwingingVineSpriteFromCurFrame(float xPixel, float yPixel, uint sprite, int length, int curvature, SPRITE::Mode mode = SPRITE::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawSwingingVineSpriteFromCurFrame));
		engine->RegisterGlobalFunction("void jjDrawTile(float xPixel, float yPixel, uint16 tile, TILE::Quadrant tileQuadrant = TILE::ALLQUADRANTS, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawTile));
		engine->RegisterGlobalFunction("void jjDrawString(float xPixel, float yPixel, const ::string &in text, STRING::Size size = STRING::SMALL, STRING::Mode mode = STRING::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawString));
		engine->RegisterGlobalFunction("void jjDrawString(float xPixel, float yPixel, const ::string &in text, STRING::Size size, const jjTEXTAPPEARANCE &in appearance, uint8 param1 = 0, SPRITE::Mode spriteMode = SPRITE::PALSHIFT, uint8 param2 = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjDrawStringEx));
		engine->RegisterGlobalFunction("int jjGetStringWidth(const ::string &in text, STRING::Size size, const jjTEXTAPPEARANCE &in style)", JJ_FN(jjGetStringWidth));

		engine->SetDefaultNamespace("TEXTURE");
		engine->RegisterEnum("Texture");
		engine->RegisterEnumValue("Texture", "FROMTILES", 0);
		engine->RegisterEnumValue("Texture", "LAYER8", 0);
		engine->RegisterEnumValue("Texture", "NORMAL", 1);
		engine->RegisterEnumValue("Texture", "PSYCH", 2);
		engine->RegisterEnumValue("Texture", "MEDIVO", 3);
		engine->RegisterEnumValue("Texture", "DIAMONDUSBETA", 4);
		engine->RegisterEnumValue("Texture", "WISETYNESS", 5);
		engine->RegisterEnumValue("Texture", "BLADE", 6);
		engine->RegisterEnumValue("Texture", "MEZ02", 7);
		engine->RegisterEnumValue("Texture", "WINDSTORMFORTRESS", 8);
		engine->RegisterEnumValue("Texture", "RANEFORUSV", 9);
		engine->RegisterEnumValue("Texture", "CORRUPTEDSANCTUARY", 10);
		engine->RegisterEnumValue("Texture", "XARGON", 11);
		engine->RegisterEnumValue("Texture", "ICTUBELECTRIC", 12);
		engine->RegisterEnumValue("Texture", "WTF", 13);
		engine->RegisterEnumValue("Texture", "MUCKAMOKNIGHT", 14);
		engine->RegisterEnumValue("Texture", "DESOLATION", 15);
		engine->RegisterEnumValue("Texture", "CUSTOM", ~0);
		engine->RegisterEnum("Style");
		engine->RegisterEnumValue("Style", "WARPHORIZON", tbgModeWARPHORIZON);
		engine->RegisterEnumValue("Style", "TUNNEL", tbgModeTUNNEL);
		engine->RegisterEnumValue("Style", "MENU", tbgModeMENU);
		engine->RegisterEnumValue("Style", "TILEMENU", tbgModeTILEMENU);
		engine->RegisterEnumValue("Style", "WAVE", tbgModeWAVE);
		engine->RegisterEnumValue("Style", "CYLINDER", tbgModeCYLINDER);
		engine->RegisterEnumValue("Style", "REFLECTION", tbgModeREFLECTION);
		engine->SetDefaultNamespace("");

		engine->RegisterGlobalFunction("void jjSetDarknessColor(jjPALCOLOR color = jjPALCOLOR())", JJ_FN(jjSetDarknessColor));
		engine->RegisterGlobalFunction("void jjSetFadeColors(uint8 red, uint8 green, uint8 blue)", JJ_FN(jjSetFadeColors));
		engine->RegisterGlobalFunction("void jjSetFadeColors(uint8 paletteColorID = 207)", JJ_FN(jjSetFadeColorsFromPalette));
		engine->RegisterGlobalFunction("void jjSetFadeColors(jjPALCOLOR color)", JJ_FN(jjSetFadeColorsFromPalcolor));
		engine->RegisterGlobalFunction("jjPALCOLOR jjGetFadeColors()", JJ_FN(jjGetFadeColors));
		engine->RegisterGlobalFunction("void jjUpdateTexturedBG()", JJ_FN(jjUpdateTexturedBG)); // Deprecated
		engine->RegisterGlobalFunction("TEXTURE::Texture get_jjTexturedBGTexture()", JJ_FN(get_jjTexturedBGTexture));
		engine->RegisterGlobalFunction("TEXTURE::Texture set_jjTexturedBGTexture(TEXTURE::Texture)", JJ_FN(set_jjTexturedBGTexture));
		engine->RegisterGlobalFunction("TEXTURE::Style get_jjTexturedBGStyle()", JJ_FN(get_jjTexturedBGStyle));
		engine->RegisterGlobalFunction("TEXTURE::Style set_jjTexturedBGStyle(TEXTURE::Style)", JJ_FN(set_jjTexturedBGStyle));
		engine->RegisterGlobalFunction("bool get_jjTexturedBGUsed()", JJ_FN(get_jjTexturedBGUsed));
		engine->RegisterGlobalFunction("bool set_jjTexturedBGUsed(bool)", JJ_FN(set_jjTexturedBGUsed));
		engine->RegisterGlobalFunction("bool get_jjTexturedBGStars()", JJ_FN(get_jjTexturedBGStars));
		engine->RegisterGlobalFunction("bool set_jjTexturedBGStars(bool)", JJ_FN(set_jjTexturedBGStars));
		engine->RegisterGlobalFunction("float get_jjTexturedBGFadePositionX()", JJ_FN(get_jjTexturedBGFadePositionX));
		engine->RegisterGlobalFunction("float set_jjTexturedBGFadePositionX(float value)", JJ_FN(set_jjTexturedBGFadePositionX));
		engine->RegisterGlobalFunction("float get_jjTexturedBGFadePositionY()", JJ_FN(get_jjTexturedBGFadePositionY));
		engine->RegisterGlobalFunction("float set_jjTexturedBGFadePositionY(float value)", JJ_FN(set_jjTexturedBGFadePositionY));

		engine->SetDefaultNamespace("SNOWING");
		engine->RegisterEnum("Type");
		engine->RegisterEnumValue("Type", "SNOW", 0);
		engine->RegisterEnumValue("Type", "FLOWER", 1);
		engine->RegisterEnumValue("Type", "RAIN", 2);
		engine->RegisterEnumValue("Type", "LEAF", 3);
		engine->SetDefaultNamespace("");
		engine->RegisterGlobalProperty("bool jjIsSnowing", &snowing);
		engine->RegisterGlobalProperty("bool jjIsSnowingOutdoorsOnly", &snowingOutdoors);
		engine->RegisterGlobalProperty("uint8 jjSnowingIntensity", &snowingIntensity);
		engine->RegisterGlobalProperty("SNOWING::Type jjSnowingType", &snowingType);

		engine->RegisterGlobalFunction("bool get_jjTriggers(uint8)", JJ_FN(get_jjTriggers));
		engine->RegisterGlobalFunction("bool set_jjTriggers(uint8, bool)", JJ_FN(set_jjTriggers));
		engine->RegisterGlobalFunction("bool jjSwitchTrigger(uint8 id)", JJ_FN(jjSwitchTrigger));
		engine->RegisterGlobalFunction("bool jjTakeScreenshot(const string &in filename = \"\")", JJ_FN(jjTakeScreenshot));

		engine->RegisterGlobalFunction("bool get_jjEnabledASFunctions(uint8)", JJ_FN(isNumberedASFunctionEnabled));
		engine->RegisterGlobalFunction("bool set_jjEnabledASFunctions(uint8, bool)", JJ_FN(setNumberedASFunctionEnabled));
		engine->RegisterGlobalFunction("void jjEnableEachASFunction()", JJ_FN(reenableAllNumberedASFunctions));

		engine->SetDefaultNamespace("WATERLIGHT");
		engine->RegisterEnum("wl");
		engine->RegisterEnumValue("wl", "NONE", 0);
		engine->RegisterEnumValue("wl", "GLOBAL", 1);
		engine->RegisterEnumValue("wl", "LAGUNICUS", 3);
		engine->SetDefaultNamespace("WATERINTERACTION");
		engine->RegisterEnum("WaterInteraction");
		engine->RegisterEnumValue("WaterInteraction", "POSITIONBASED", waterInteraction_POSITIONBASED);
		engine->RegisterEnumValue("WaterInteraction", "SWIM", waterInteraction_SWIM);
		engine->RegisterEnumValue("WaterInteraction", "LOWGRAVITY", waterInteraction_LOWGRAVITY);
		engine->SetDefaultNamespace("");
		engine->RegisterGlobalProperty("WATERLIGHT::wl jjWaterLighting", &waterLightMode);
		engine->RegisterGlobalProperty("WATERINTERACTION::WaterInteraction jjWaterInteraction", &waterInteraction);
		engine->RegisterGlobalFunction("float get_jjWaterLevel()", JJ_FN(getWaterLevel));
		engine->RegisterGlobalFunction("float get_jjWaterTarget()", JJ_FN(getWaterLevel2));
		engine->RegisterGlobalFunction("float jjSetWaterLevel(float yPixel, bool instant)", JJ_FN(setWaterLevel));
		engine->RegisterGlobalFunction("float get_jjWaterChangeSpeed()", JJ_FN(get_waterChangeSpeed));
		engine->RegisterGlobalFunction("float set_jjWaterChangeSpeed(float)", JJ_FN(set_waterChangeSpeed));
		engine->RegisterGlobalFunction("int get_jjWaterLayer()", JJ_FN(get_waterLayer));
		engine->RegisterGlobalFunction("int set_jjWaterLayer(int)", JJ_FN(set_waterLayer));
		engine->RegisterGlobalFunction("void jjSetWaterGradient(uint8 red1, uint8 green1, uint8 blue1, uint8 red2, uint8 green2, uint8 blue2)", JJ_FN(setWaterGradient));
		engine->RegisterGlobalFunction("void jjSetWaterGradient(jjPALCOLOR color1, jjPALCOLOR color2)", JJ_FN(setWaterGradientFromColors));
		engine->RegisterGlobalFunction("void jjSetWaterGradient()", JJ_FN(setWaterGradientToTBG));
		engine->RegisterGlobalFunction("void jjResetWaterGradient()", JJ_FN(resetWaterGradient));

		engine->RegisterGlobalFunction("void jjTriggerRock(uint8 id)", JJ_FN(triggerRock));

		engine->RegisterGlobalFunction("void jjNxt(const string &in filename, bool warp = false, bool fast = false)", JJ_FN(cycleTo));
		engine->RegisterGlobalFunction("void jjNxt(bool warp = false, bool fast = false)", JJ_FN(jjNxt));

		engine->RegisterGlobalFunction("bool get_jjEnabledTeams(uint8)", JJ_FN(getEnabledTeam));

		engine->RegisterGlobalProperty("uint8 jjKeyChat", &ChatKey);
		engine->RegisterGlobalFunction("bool get_jjKey(uint8)", JJ_FN(getKeyDown));
		engine->RegisterGlobalFunction("int get_jjMouseX()", JJ_FN(getCursorX));
		engine->RegisterGlobalFunction("int get_jjMouseY()", JJ_FN(getCursorY));

		engine->RegisterGlobalFunction("bool jjMusicLoad(string &in filename, bool forceReload = false, bool temporary = false)", JJ_FN(jjMusicLoad));
		engine->RegisterGlobalFunction("void jjMusicStop()", JJ_FN(jjMusicStop));
		engine->RegisterGlobalFunction("void jjMusicPlay()", JJ_FN(jjMusicPlay));
		engine->RegisterGlobalFunction("void jjMusicPause()", JJ_FN(jjMusicPause));
		engine->RegisterGlobalFunction("void jjMusicResume()", JJ_FN(jjMusicResume));

		engine->SetDefaultNamespace("SOUND");
		engine->RegisterEnum("Sample");
		engine->SetDefaultNamespace("");
		engine->RegisterGlobalFunction("void jjSample(float xPixel, float yPixel, SOUND::Sample sample, int volume = 63, int frequency = 0)", JJ_FN(playSample));
		engine->RegisterGlobalFunction("int jjSampleLooped(float xPixel, float yPixel, SOUND::Sample sample, int channel, int volume = 63, int frequency = 0)", JJ_FN(playLoopedSample));
		engine->RegisterGlobalFunction("void jjSamplePriority(SOUND::Sample sample)", JJ_FN(playPrioritySample));
		engine->RegisterGlobalFunction("bool jjSampleIsLoaded(SOUND::Sample sample)", JJ_FN(isSampleLoaded));
		engine->RegisterGlobalFunction("bool jjSampleLoad(SOUND::Sample sample, string& in filename)", JJ_FN(loadSample));

		engine->RegisterGlobalProperty("const bool jjSoundEnabled", &soundEnabled);
		engine->RegisterGlobalProperty("const bool jjSoundFXActive", &soundFXActive);
		engine->RegisterGlobalProperty("const bool jjMusicActive", &musicActive);
		engine->RegisterGlobalProperty("const int jjSoundFXVolume", &soundFXVolume);
		engine->RegisterGlobalProperty("const int jjMusicVolume", &musicVolume);
		engine->RegisterGlobalProperty("int jjEcho", &levelEcho);

		engine->RegisterGlobalProperty("bool jjWarpsTransmuteCoins", &warpsTransmuteCoins);
		engine->RegisterGlobalProperty("bool jjDelayGeneratedCrateOrigins", &delayGeneratedCrateOrigins);
		engine->RegisterGlobalFunction("bool get_jjUseLayer8Speeds()", JJ_FN(getUseLayer8Speeds));
		engine->RegisterGlobalFunction("bool set_jjUseLayer8Speeds(bool)", JJ_FN(setUseLayer8Speeds));

		engine->RegisterGlobalProperty("bool jjPlayersStickToSlopes", &playersStickToSlopes);
		engine->RegisterGlobalProperty("bool jjSugarRushAllowed", &g_levelHasFood);
		engine->RegisterGlobalProperty("bool jjSugarRushesAllowed", &g_levelHasFood);

		engine->RegisterObjectType("jjWEAPON", sizeof(jjWEAPON), asOBJ_REF | asOBJ_NOCOUNT);
		engine->RegisterGlobalFunction("jjWEAPON@ get_jjWeapons(int)", JJ_FN(get_jjWEAPON));
		engine->RegisterObjectProperty("jjWEAPON", "bool infinite", asOFFSET(jjWEAPON, infinite));
		engine->RegisterObjectProperty("jjWEAPON", "bool replenishes", asOFFSET(jjWEAPON, replenishes));
		engine->RegisterObjectProperty("jjWEAPON", "bool replacedByShield", asOFFSET(jjWEAPON, replacedByShield));
		engine->RegisterObjectProperty("jjWEAPON", "bool replacedByBubbles", asOFFSET(jjWEAPON, replacedByBubbles));
		engine->RegisterObjectProperty("jjWEAPON", "bool comesFromGunCrates", asOFFSET(jjWEAPON, comesFromGunCrates));
		engine->RegisterObjectProperty("jjWEAPON", "bool gradualAim", asOFFSET(jjWEAPON, gradualAim));
		engine->RegisterObjectProperty("jjWEAPON", "int multiplier", asOFFSET(jjWEAPON, multiplier));
		engine->RegisterObjectProperty("jjWEAPON", "int maximum", asOFFSET(jjWEAPON, maximum));
		engine->RegisterObjectProperty("jjWEAPON", "int gemsLost", asOFFSET(jjWEAPON, gemsLost));
		engine->RegisterObjectProperty("jjWEAPON", "int gemsLostPowerup", asOFFSET(jjWEAPON, gemsLostPowerup));
		engine->RegisterObjectProperty("jjWEAPON", "int8 style", asOFFSET(jjWEAPON, style));
		engine->RegisterObjectProperty("jjWEAPON", "SPREAD::Spread spread", asOFFSET(jjWEAPON, spread));
		engine->RegisterObjectProperty("jjWEAPON", "bool defaultSample", asOFFSET(jjWEAPON, defaultSample));
		engine->RegisterObjectProperty("jjWEAPON", "bool allowed", asOFFSET(jjWEAPON, allowed));
		engine->RegisterObjectProperty("jjWEAPON", "bool allowedPowerup", asOFFSET(jjWEAPON, allowedPowerup));
		engine->RegisterObjectProperty("jjWEAPON", "bool comesFromBirds", asOFFSET(jjWEAPON, comesFromBirds));
		engine->RegisterObjectProperty("jjWEAPON", "bool comesFromBirdsPowerup", asOFFSET(jjWEAPON, comesFromBirdsPowerup));

		engine->SetDefaultNamespace("AIR");
		engine->RegisterEnum("Jump");
		engine->RegisterEnumValue("Jump", "NONE", airjumpNONE);
		engine->RegisterEnumValue("Jump", "HELICOPTER", airjumpHELICOPTER);
		engine->RegisterEnumValue("Jump", "DOUBLEJUMP", airjumpSPAZ);
		engine->SetDefaultNamespace("GROUND");
		engine->RegisterEnum("Jump");
		engine->RegisterEnumValue("Jump", "CROUCH", groundjumpNONE);
		engine->RegisterEnumValue("Jump", "JUMP", groundjumpREGULARJUMP);
		engine->RegisterEnumValue("Jump", "JAZZ", groundjumpJAZZ);
		engine->RegisterEnumValue("Jump", "SPAZ", groundjumpSPAZ);
		engine->RegisterEnumValue("Jump", "LORI", groundjumpLORI);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectType("jjCHARACTER", sizeof(jjCHARACTER), asOBJ_REF | asOBJ_NOCOUNT);
		engine->RegisterGlobalFunction("jjCHARACTER@ get_jjCharacters(CHAR::Char)", JJ_FN(get_jjCHARACTER));
		engine->RegisterObjectProperty("jjCHARACTER", "AIR::Jump airJump", asOFFSET(jjCHARACTER, airJump));
		engine->RegisterObjectProperty("jjCHARACTER", "GROUND::Jump groundJump", asOFFSET(jjCHARACTER, groundJump));
		engine->RegisterObjectProperty("jjCHARACTER", "int doubleJumpCountMax", asOFFSET(jjCHARACTER, doubleJumpCountMax));
		engine->RegisterObjectProperty("jjCHARACTER", "float doubleJumpXSpeed", asOFFSET(jjCHARACTER, doubleJumpXSpeed));
		engine->RegisterObjectProperty("jjCHARACTER", "float doubleJumpYSpeed", asOFFSET(jjCHARACTER, doubleJumpYSpeed));
		engine->RegisterObjectProperty("jjCHARACTER", "int helicopterDurationMax", asOFFSET(jjCHARACTER, helicopterDurationMax));
		engine->RegisterObjectProperty("jjCHARACTER", "float helicopterXSpeed", asOFFSET(jjCHARACTER, helicopterXSpeed));
		engine->RegisterObjectProperty("jjCHARACTER", "float helicopterYSpeed", asOFFSET(jjCHARACTER, helicopterYSpeed));
		engine->RegisterObjectProperty("jjCHARACTER", "bool canHurt", asOFFSET(jjCHARACTER, canHurt));
		engine->RegisterObjectProperty("jjCHARACTER", "bool canRun", asOFFSET(jjCHARACTER, canRun));
		engine->RegisterObjectProperty("jjCHARACTER", "bool morphBoxCycle", asOFFSET(jjCHARACTER, morphBoxCycle));

		engine->SetDefaultNamespace("CREATOR");
		engine->RegisterEnum("Type");
		engine->RegisterEnumValue("Type", "OBJECT", 0);
		engine->RegisterEnumValue("Type", "LEVEL", 16384);
		engine->RegisterEnumValue("Type", "PLAYER", 32768);
		engine->SetDefaultNamespace("AREA");
		engine->RegisterEnum("Area");
		engine->SetDefaultNamespace("OBJECT");
		engine->RegisterEnum("Object");
		engine->SetDefaultNamespace("ANIM");
		engine->RegisterEnum("Set");
		engine->SetDefaultNamespace("");

		engine->RegisterGlobalFunction("int jjEventGet(uint16 xTile, uint16 yTile)", JJ_FN(GetEvent));
		engine->RegisterGlobalFunction("int jjParameterGet(uint16 xTile, uint16 yTile, int offset, int length)", JJ_FN(GetEventParamWrapper));
		engine->RegisterGlobalFunction("void jjEventSet(uint16 xTile, uint16 yTile, uint8 newEventID)", JJ_FN(SetEventByte));
		engine->RegisterGlobalFunction("void jjParameterSet(uint16 xTile, uint16 yTile, int8 offset, int8 length, int newValue)", JJ_FN(SetEventParam));
		engine->RegisterGlobalFunction("uint8 get_jjTileType(uint16)", JJ_FN(GetTileType));
		engine->RegisterGlobalFunction("uint8 set_jjTileType(uint16,uint8)", JJ_FN(SetTileType));

		engine->SetDefaultNamespace("LIGHT");
		engine->RegisterEnum("Enforce");
		engine->RegisterEnumValue("Enforce", "OPTIONAL", ambientLighting_OPTIONAL);
		engine->RegisterEnumValue("Enforce", "BASIC", ambientLighting_BASIC);
		engine->RegisterEnumValue("Enforce", "COMPLETE", ambientLighting_COMPLETE);

		engine->SetDefaultNamespace("");
		engine->RegisterGlobalProperty("LIGHT::Enforce jjEnforceLighting", &enforceAmbientLighting);

		engine->SetDefaultNamespace("STATE");
		engine->RegisterEnum("State");
		engine->SetDefaultNamespace("BEHAVIOR");
		engine->RegisterEnum("Behavior");

		engine->SetDefaultNamespace("LIGHT");
		engine->RegisterEnum("Type");
		engine->RegisterEnumValue("Type", "NONE", 0);
		engine->RegisterEnumValue("Type", "NORMAL", 3);
		engine->RegisterEnumValue("Type", "POINT", 1);
		engine->RegisterEnumValue("Type", "POINT2", 2);
		engine->RegisterEnumValue("Type", "FLICKER", 4);
		engine->RegisterEnumValue("Type", "BRIGHT", 5);
		engine->RegisterEnumValue("Type", "LASERBEAM", 6);
		engine->RegisterEnumValue("Type", "LASER", 7);
		engine->RegisterEnumValue("Type", "RING", 8);
		engine->RegisterEnumValue("Type", "RING2", 9);
		engine->RegisterEnumValue("Type", "PLAYER", 10);

		engine->SetDefaultNamespace("HANDLING");
		engine->RegisterEnum("Bullet");
		engine->RegisterEnumValue("Bullet", "HURTBYBULLET", 0);
		engine->RegisterEnumValue("Bullet", "IGNOREBULLET", 1);
		engine->RegisterEnumValue("Bullet", "DESTROYBULLET", 2);
		engine->RegisterEnumValue("Bullet", "DETECTBULLET", 3);
		engine->RegisterEnum("Player");
		engine->RegisterEnumValue("Player", "ENEMY", 0);
		engine->RegisterEnumValue("Player", "PLAYERBULLET", 1);
		engine->RegisterEnumValue("Player", "ENEMYBULLET", 2);
		engine->RegisterEnumValue("Player", "PARTICLE", 3);
		engine->RegisterEnumValue("Player", "EXPLOSION", 4);
		engine->RegisterEnumValue("Player", "PICKUP", 5);
		engine->RegisterEnumValue("Player", "DELAYEDPICKUP", 6);
		engine->RegisterEnumValue("Player", "HURT", 7);
		engine->RegisterEnumValue("Player", "SPECIAL", 8);
		engine->RegisterEnumValue("Player", "DYING", 9);
		engine->RegisterEnumValue("Player", "SPECIALDONE", 10);
		engine->RegisterEnumValue("Player", "SELFCOLLISION", 11);
		engine->SetDefaultNamespace("");

		// TODO
		engine->RegisterObjectType("jjOBJ", sizeof(jjOBJ), asOBJ_REF /*| asOBJ_NOCOUNT*/);
		engine->RegisterObjectBehaviour("jjOBJ", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjOBJ, AddRef));
		engine->RegisterObjectBehaviour("jjOBJ", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjOBJ, Release));
		engine->RegisterGlobalFunction("jjOBJ @get_jjObjects(int)", JJ_FN(get_jjObjects));
		engine->RegisterGlobalFunction("jjOBJ @get_jjObjectPresets(uint8)", JJ_FN(get_jjObjectPresets));
		engine->RegisterGlobalProperty("const int jjObjectCount", &jjObjectCount);
		engine->RegisterGlobalProperty("const int jjObjectMax", &jjObjectMax);
		engine->RegisterObjectMethod("jjOBJ", "bool get_isActive() const", JJ_METHOD(jjOBJ, get_isActive));

		engine->RegisterObjectMethod("jjPLAYER", "LIGHT::Type get_lightType() const", JJ_METHOD(jjPLAYER, get_lightType));
		engine->RegisterObjectMethod("jjPLAYER", "LIGHT::Type set_lightType(LIGHT::Type)", JJ_METHOD(jjPLAYER, set_lightType));

		engine->RegisterObjectMethod("jjPLAYER", "bool doesCollide(const jjOBJ@ object, bool always = false) const", JJ_METHOD(jjPLAYER, doesCollide));
		engine->RegisterObjectMethod("jjPLAYER", "int getObjectHitForce(const jjOBJ@ target = null) const", JJ_METHOD(jjPLAYER, getObjectHitForce));
		engine->RegisterObjectMethod("jjPLAYER", "bool objectHit(jjOBJ@ target, int force, HANDLING::Player playerHandling)", JJ_METHOD(jjPLAYER, objectHit));
		engine->RegisterObjectMethod("jjOBJ", "jjOBJ@ objectHit(jjOBJ@ target, HANDLING::Player playerHandling)", JJ_METHOD(jjOBJ, objectHit));
		engine->RegisterObjectMethod("jjOBJ", "void blast(int maxDistance, bool blastObjects)", JJ_METHOD(jjOBJ, blast));

		engine->RegisterObjectMethod("jjPLAYER", "bool isEnemy(const jjPLAYER &in victim) const", JJ_METHOD(jjPLAYER, isEnemy));

		engine->RegisterObjectMethod("jjPLAYER", "ANIM::Set get_setID() const", JJ_METHOD(jjPLAYER, get_setID));
		engine->RegisterObjectMethod("jjPLAYER", "uint16 get_curAnim() const", JJ_METHOD(jjPLAYER, get_curAnim));
		engine->RegisterObjectMethod("jjPLAYER", "uint get_curFrame() const", JJ_METHOD(jjPLAYER, get_curFrame));
		engine->RegisterObjectMethod("jjPLAYER", "uint8 get_frameID() const", JJ_METHOD(jjPLAYER, get_frameID));

		engine->RegisterFuncdef("void jjVOIDFUNCOBJ(jjOBJ@)");
		engine->RegisterObjectType("jjBEHAVIOR", sizeof(jjBEHAVIOR), asOBJ_VALUE | asOBJ_APP_CLASS_CDA);
		engine->RegisterObjectBehaviour("jjBEHAVIOR", asBEHAVE_CONSTRUCT, "void f()", JJ_OBJLAST(jjBEHAVIOR::Create));
		engine->RegisterObjectBehaviour("jjBEHAVIOR", asBEHAVE_CONSTRUCT, "void f(const BEHAVIOR::Behavior &in behavior)", JJ_OBJLAST(jjBEHAVIOR::CreateFromBehavior));
		engine->RegisterObjectBehaviour("jjBEHAVIOR", asBEHAVE_DESTRUCT, "void f()", JJ_OBJLAST(jjBEHAVIOR::Destroy));

		engine->RegisterInterface("jjBEHAVIORINTERFACE");
		engine->RegisterInterfaceMethod("jjBEHAVIORINTERFACE", "void onBehave(jjOBJ@ obj)");

		engine->RegisterObjectMethod("jjBEHAVIOR", "jjBEHAVIOR& opAssign(const jjBEHAVIOR &in)", JJ_METHODPR(jjBEHAVIOR, operator=, (const jjBEHAVIOR&), jjBEHAVIOR&));
		engine->RegisterObjectMethod("jjBEHAVIOR", "jjBEHAVIOR& opAssign(BEHAVIOR::Behavior)", JJ_METHODPR(jjBEHAVIOR, operator=, (uint32_t), jjBEHAVIOR&));
		engine->RegisterObjectMethod("jjBEHAVIOR", "jjBEHAVIOR& opAssign(jjVOIDFUNCOBJ@+)", JJ_METHODPR(jjBEHAVIOR, operator=, (asIScriptFunction*), jjBEHAVIOR&));
		engine->RegisterObjectMethod("jjBEHAVIOR", "jjBEHAVIOR& opAssign(jjBEHAVIORINTERFACE@+)", JJ_METHODPR(jjBEHAVIOR, operator=, (asIScriptObject*), jjBEHAVIOR&));
		engine->RegisterObjectMethod("jjBEHAVIOR", "bool opEquals(const jjBEHAVIOR &in) const", JJ_METHODPR(jjBEHAVIOR, operator==, (const jjBEHAVIOR&) const, bool));
		engine->RegisterObjectMethod("jjBEHAVIOR", "bool opEquals(BEHAVIOR::Behavior) const", JJ_METHODPR(jjBEHAVIOR, operator==, (uint32_t) const, bool));
		engine->RegisterObjectMethod("jjBEHAVIOR", "bool opEquals(const jjVOIDFUNCOBJ@+) const", JJ_METHODPR(jjBEHAVIOR, operator==, (const asIScriptFunction*) const, bool));
		engine->RegisterObjectMethod("jjBEHAVIOR", "BEHAVIOR::Behavior opConv() const", JJ_METHOD(jjBEHAVIOR, operator uint32_t));
		engine->RegisterObjectMethod("jjBEHAVIOR", "jjVOIDFUNCOBJ@ opCast() const", JJ_METHOD(jjBEHAVIOR, CastToFunction));
		engine->RegisterObjectMethod("jjBEHAVIOR", "jjBEHAVIORINTERFACE@ opCast() const", JJ_METHOD(jjBEHAVIOR, CastToObject));

		engine->RegisterObjectProperty("jjOBJ", "jjBEHAVIOR behavior", asOFFSET(jjOBJ, behavior));

		engine->RegisterObjectMethod("jjOBJ", "void behave(BEHAVIOR::Behavior behavior = BEHAVIOR::DEFAULT, bool draw = true)", JJ_METHOD(jjOBJ, behave1));
		engine->RegisterObjectMethod("jjOBJ", "void behave(jjBEHAVIOR behavior, bool draw = true)", JJ_METHOD(jjOBJ, behave2));
		engine->RegisterObjectMethod("jjOBJ", "void behave(jjVOIDFUNCOBJ@+ behavior, bool draw = true)", JJ_METHOD(jjOBJ, behave3));

		engine->RegisterGlobalFunction("int jjAddObject(uint8 eventID, float xPixel, float yPixel, uint16 creatorID = 0, CREATOR::Type creatorType = CREATOR::OBJECT, BEHAVIOR::Behavior behavior = BEHAVIOR::DEFAULT)", JJ_FN(jjOBJ::jjAddObject));
		engine->RegisterGlobalFunction("int jjAddObject(uint8 eventID, float xPixel, float xPixel, uint16 creatorID, CREATOR::Type creatorType, jjVOIDFUNCOBJ@+ behavior)", JJ_FN(jjOBJ::jjAddObjectEx));

		engine->RegisterObjectProperty("jjOBJ", "float xOrg", asOFFSET(jjOBJ, xOrg));
		engine->RegisterObjectProperty("jjOBJ", "float yOrg", asOFFSET(jjOBJ, yOrg));
		engine->RegisterObjectProperty("jjOBJ", "float xPos", asOFFSET(jjOBJ, xPos));
		engine->RegisterObjectProperty("jjOBJ", "float yPos", asOFFSET(jjOBJ, yPos));
		engine->RegisterObjectProperty("jjOBJ", "float xSpeed", asOFFSET(jjOBJ, xSpeed));
		engine->RegisterObjectProperty("jjOBJ", "float ySpeed", asOFFSET(jjOBJ, ySpeed));
		engine->RegisterObjectProperty("jjOBJ", "float xAcc", asOFFSET(jjOBJ, xAcc));
		engine->RegisterObjectProperty("jjOBJ", "float yAcc", asOFFSET(jjOBJ, yAcc));
		engine->RegisterObjectProperty("jjOBJ", "int counter", asOFFSET(jjOBJ, counter));
		engine->RegisterObjectProperty("jjOBJ", "uint curFrame", asOFFSET(jjOBJ, curFrame));
		engine->RegisterObjectMethod("jjOBJ", "uint determineCurFrame(bool change = true)", JJ_METHOD(jjOBJ, determineCurFrame));
		engine->RegisterObjectProperty("jjOBJ", "int age", asOFFSET(jjOBJ, age));
		engine->RegisterObjectProperty("jjOBJ", "int creator", asOFFSET(jjOBJ, creator)); // Deprecated
		engine->RegisterObjectMethod("jjOBJ", "uint16 get_creatorID() const", JJ_METHOD(jjOBJ, get_creatorID));
		engine->RegisterObjectMethod("jjOBJ", "uint16 set_creatorID(uint16)", JJ_METHOD(jjOBJ, set_creatorID));
		engine->RegisterObjectMethod("jjOBJ", "CREATOR::Type get_creatorType() const", JJ_METHOD(jjOBJ, get_creatorType));
		engine->RegisterObjectMethod("jjOBJ", "CREATOR::Type set_creatorType(CREATOR::Type)", JJ_METHOD(jjOBJ, set_creatorType));
		engine->RegisterObjectProperty("jjOBJ", "int16 curAnim", asOFFSET(jjOBJ, curAnim));
		engine->RegisterObjectMethod("jjOBJ", "int16 determineCurAnim(uint8 setID, uint8 animation, bool change = true)", JJ_METHOD(jjOBJ, determineCurAnim));

		engine->RegisterObjectProperty("jjOBJ", "int16 killAnim", asOFFSET(jjOBJ, killAnim));
		engine->RegisterObjectProperty("jjOBJ", "uint8 freeze", asOFFSET(jjOBJ, freeze));
		engine->RegisterObjectProperty("jjOBJ", "uint8 lightType", asOFFSET(jjOBJ, lightType));
		engine->RegisterObjectProperty("jjOBJ", "int8 frameID", asOFFSET(jjOBJ, frameID));
		engine->RegisterObjectProperty("jjOBJ", "int8 noHit", asOFFSET(jjOBJ, noHit)); // Deprecated
		engine->RegisterObjectMethod("jjOBJ", "HANDLING::Bullet get_bulletHandling() const", JJ_METHOD(jjOBJ, get_bulletHandling));
		engine->RegisterObjectMethod("jjOBJ", "HANDLING::Bullet set_bulletHandling(HANDLING::Bullet)", JJ_METHOD(jjOBJ, set_bulletHandling));
		engine->RegisterObjectMethod("jjOBJ", "bool get_causesRicochet() const", JJ_METHOD(jjOBJ, get_ricochet));
		engine->RegisterObjectMethod("jjOBJ", "bool set_causesRicochet(bool)", JJ_METHOD(jjOBJ, set_ricochet));
		engine->RegisterObjectMethod("jjOBJ", "bool get_isFreezable() const", JJ_METHOD(jjOBJ, get_freezable));
		engine->RegisterObjectMethod("jjOBJ", "bool set_isFreezable(bool)", JJ_METHOD(jjOBJ, set_freezable));
		engine->RegisterObjectMethod("jjOBJ", "bool get_isBlastable() const", JJ_METHOD(jjOBJ, get_blastable));
		engine->RegisterObjectMethod("jjOBJ", "bool set_isBlastable(bool)", JJ_METHOD(jjOBJ, set_blastable));
		engine->RegisterObjectProperty("jjOBJ", "int8 energy", asOFFSET(jjOBJ, energy));
		engine->RegisterObjectProperty("jjOBJ", "int8 light", asOFFSET(jjOBJ, light));
		engine->RegisterObjectProperty("jjOBJ", "uint8 objType", asOFFSET(jjOBJ, objType)); // Deprecated
		engine->RegisterObjectMethod("jjOBJ", "HANDLING::Player get_playerHandling() const", JJ_METHOD(jjOBJ, get_playerHandling));
		engine->RegisterObjectMethod("jjOBJ", "HANDLING::Player set_playerHandling(HANDLING::Player)", JJ_METHOD(jjOBJ, set_playerHandling));
		engine->RegisterObjectMethod("jjOBJ", "bool get_isTarget() const", JJ_METHOD(jjOBJ, get_isTarget));
		engine->RegisterObjectMethod("jjOBJ", "bool set_isTarget(bool)", JJ_METHOD(jjOBJ, set_isTarget));
		engine->RegisterObjectMethod("jjOBJ", "bool get_triggersTNT() const", JJ_METHOD(jjOBJ, get_triggersTNT));
		engine->RegisterObjectMethod("jjOBJ", "bool set_triggersTNT(bool)", JJ_METHOD(jjOBJ, set_triggersTNT));
		engine->RegisterObjectMethod("jjOBJ", "bool get_deactivates() const", JJ_METHOD(jjOBJ, get_deactivates));
		engine->RegisterObjectMethod("jjOBJ", "bool set_deactivates(bool)", JJ_METHOD(jjOBJ, set_deactivates));
		engine->RegisterObjectMethod("jjOBJ", "bool get_scriptedCollisions() const", JJ_METHOD(jjOBJ, get_scriptedCollisions));
		engine->RegisterObjectMethod("jjOBJ", "bool set_scriptedCollisions(bool)", JJ_METHOD(jjOBJ, set_scriptedCollisions));
		engine->RegisterObjectProperty("jjOBJ", "int8 state", asOFFSET(jjOBJ, state));
		engine->RegisterObjectProperty("jjOBJ", "uint16 points", asOFFSET(jjOBJ, points));
		engine->RegisterObjectProperty("jjOBJ", "uint8 eventID", asOFFSET(jjOBJ, eventID));
		engine->RegisterObjectProperty("jjOBJ", "int8 direction", asOFFSET(jjOBJ, direction));
		engine->RegisterObjectProperty("jjOBJ", "uint8 justHit", asOFFSET(jjOBJ, justHit));
		engine->RegisterObjectProperty("jjOBJ", "int8 oldState", asOFFSET(jjOBJ, oldState));
		engine->RegisterObjectProperty("jjOBJ", "int animSpeed", asOFFSET(jjOBJ, animSpeed));
		engine->RegisterObjectProperty("jjOBJ", "int special", asOFFSET(jjOBJ, special));
		engine->RegisterObjectMethod("jjOBJ", "int get_var(uint8) const", JJ_METHOD(jjOBJ, get_var));
		engine->RegisterObjectMethod("jjOBJ", "int set_var(uint8, int)", JJ_METHOD(jjOBJ, set_var));
		engine->RegisterObjectProperty("jjOBJ", "uint8 doesHurt", asOFFSET(jjOBJ, doesHurt));
		engine->RegisterObjectProperty("jjOBJ", "uint8 counterEnd", asOFFSET(jjOBJ, counterEnd));
		engine->RegisterObjectProperty("jjOBJ", "const int16 objectID", asOFFSET(jjOBJ, objectID));

		engine->RegisterGlobalFunction("void jjDeleteObject(int objectID)", JJ_FN(jjOBJ::jjDeleteObject));
		engine->RegisterGlobalFunction("void jjKillObject(int objectID)", JJ_FN(jjOBJ::jjKillObject));
		engine->RegisterGlobalProperty("const bool jjDeactivatingBecauseOfDeath", &jjDeactivatingBecauseOfDeath);

		engine->RegisterObjectMethod("jjOBJ", "int draw()", JJ_METHOD(jjOBJ, draw));
		engine->RegisterObjectMethod("jjOBJ", "int beSolid(bool shouldCheckForStompingLocalPlayers = false)", JJ_METHOD(jjOBJ, beSolid));
		engine->RegisterObjectMethod("jjOBJ", "void bePlatform(float xOld, float yOld, int width = 0, int height = 0)", JJ_METHOD(jjOBJ, bePlatform));
		engine->RegisterObjectMethod("jjOBJ", "void clearPlatform()", JJ_METHOD(jjOBJ, clearPlatform));
		engine->RegisterObjectMethod("jjOBJ", "void putOnGround(bool precise = false)", JJ_METHOD(jjOBJ, putOnGround));
		engine->RegisterObjectMethod("jjOBJ", "bool ricochet()", JJ_METHOD(jjOBJ, ricochet));
		engine->RegisterObjectMethod("jjOBJ", "int unfreeze(int style)", JJ_METHOD(jjOBJ, unfreeze));
		engine->RegisterObjectMethod("jjOBJ", "void delete()", JJ_METHOD(jjOBJ, deleteObject));
		engine->RegisterObjectMethod("jjOBJ", "void deactivate()", JJ_METHOD(jjOBJ, deactivate));
		engine->RegisterObjectMethod("jjOBJ", "void pathMovement()", JJ_METHOD(jjOBJ, pathMovement));
		engine->RegisterObjectMethod("jjOBJ", "int fireBullet(uint8 eventID) const", JJ_METHOD(jjOBJ, fireBullet));
		engine->RegisterObjectMethod("jjOBJ", "void particlePixelExplosion(int style) const", JJ_METHOD(jjOBJ, particlePixelExplosion));
		engine->RegisterObjectMethod("jjOBJ", "void grantPickup(jjPLAYER@ player, int frequency) const", JJ_METHOD(jjOBJ, grantPickup));

		engine->RegisterObjectMethod("jjOBJ", "int findNearestPlayer(int maxDistance) const", JJ_METHOD(jjOBJ, findNearestPlayer));
		engine->RegisterObjectMethod("jjOBJ", "int findNearestPlayer(int maxDistance, int &out foundDistance) const", JJ_METHOD(jjOBJ, findNearestPlayerEx));

		engine->RegisterObjectMethod("jjOBJ", "bool doesCollide(const jjOBJ@ object, bool always = false) const", JJ_METHOD(jjOBJ, doesCollide));
		engine->RegisterObjectMethod("jjOBJ", "bool doesCollide(const jjPLAYER@ player, bool always = false) const", JJ_METHOD(jjOBJ, doesCollidePlayer));

		engine->RegisterGlobalFunction("void jjAddParticleTileExplosion(uint16 xTile, uint16 yTile, uint16 tile, bool collapseSceneryStyle)", JJ_FN(jjAddParticleTileExplosion));
		engine->RegisterGlobalFunction("void jjAddParticlePixelExplosion(float xPixel, float yPixel, int curFrame, int direction, int mode)", JJ_FN(jjAddParticlePixelExplosion));

		engine->SetDefaultNamespace("PARTICLE");
		engine->RegisterEnum("Type");
		engine->RegisterEnumValue("Type", "INACTIVE", particleNONE);
		engine->RegisterEnumValue("Type", "PIXEL", particlePIXEL);
		engine->RegisterEnumValue("Type", "FIRE", particleFIRE);
		engine->RegisterEnumValue("Type", "SMOKE", particleSMOKE);
		engine->RegisterEnumValue("Type", "ICETRAIL", particleICETRAIL);
		engine->RegisterEnumValue("Type", "SPARK", particleSPARK);
		engine->RegisterEnumValue("Type", "STRING", particleSCORE);
		engine->RegisterEnumValue("Type", "SNOW", particleSNOW);
		engine->RegisterEnumValue("Type", "RAIN", particleRAIN);
		engine->RegisterEnumValue("Type", "FLOWER", particleFLOWER);
		engine->RegisterEnumValue("Type", "LEAF", particleLEAF);
		engine->RegisterEnumValue("Type", "STAR", particleSTAR);
		engine->RegisterEnumValue("Type", "TILE", particleTILE);
		engine->SetDefaultNamespace("");

		engine->RegisterObjectType("jjPARTICLE", sizeof(jjPARTICLE), asOBJ_REF | asOBJ_NOCOUNT);
		engine->RegisterGlobalFunction("jjPARTICLE @get_jjParticles(int)", JJ_FN(GetParticle));
		engine->RegisterGlobalFunction("jjPARTICLE @jjAddParticle(PARTICLE::Type type)", JJ_FN(AddParticle));
		engine->RegisterObjectProperty("jjPARTICLE", "float xPos", asOFFSET(jjPARTICLE, xPos));
		engine->RegisterObjectProperty("jjPARTICLE", "float yPos", asOFFSET(jjPARTICLE, yPos));
		engine->RegisterObjectProperty("jjPARTICLE", "float xSpeed", asOFFSET(jjPARTICLE, xSpeed));
		engine->RegisterObjectProperty("jjPARTICLE", "float ySpeed", asOFFSET(jjPARTICLE, ySpeed));
		engine->RegisterObjectProperty("jjPARTICLE", "uint8 type", asOFFSET(jjPARTICLE, particleType));
		engine->RegisterObjectProperty("jjPARTICLE", "bool isActive", asOFFSET(jjPARTICLE, active));
		
		engine->RegisterObjectType("jjPARTICLEPIXEL", 9, asOBJ_VALUE | asOBJ_POD); // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLEPIXEL", "uint8 size", 0);
		engine->RegisterObjectMethod("jjPARTICLEPIXEL", "uint8 get_color(int) const", JJ_METHOD(jjPARTICLEPIXEL, get_color));
		engine->RegisterObjectMethod("jjPARTICLEPIXEL", "uint8 set_color(int, uint8)", JJ_METHOD(jjPARTICLEPIXEL, set_color));
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLEPIXEL pixel", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLEFIRE", 9, asOBJ_VALUE | asOBJ_POD);  // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLEFIRE", "uint8 size", 0);
		engine->RegisterObjectProperty("jjPARTICLEFIRE", "uint8 color", 1);
		engine->RegisterObjectProperty("jjPARTICLEFIRE", "uint8 colorStop", 2);
		engine->RegisterObjectProperty("jjPARTICLEFIRE", "int8 colorDelta", 3);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLEFIRE fire", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLESMOKE", 9, asOBJ_VALUE | asOBJ_POD);  // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLESMOKE", "uint8 countdown", 0);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLESMOKE smoke", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLEICETRAIL", 9, asOBJ_VALUE | asOBJ_POD);
		engine->RegisterObjectProperty("jjPARTICLEICETRAIL", "uint8 color", 1);
		engine->RegisterObjectProperty("jjPARTICLEICETRAIL", "uint8 colorStop", 2);
		engine->RegisterObjectProperty("jjPARTICLEICETRAIL", "int8 colorDelta", 3);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLEICETRAIL icetrail", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLESPARK", 9, asOBJ_VALUE | asOBJ_POD);  // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLESPARK", "uint8 color", 1);
		engine->RegisterObjectProperty("jjPARTICLESPARK", "uint8 colorStop", 2);
		engine->RegisterObjectProperty("jjPARTICLESPARK", "int8 colorDelta", 3);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLESPARK spark", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLESTRING", 9, asOBJ_VALUE | asOBJ_POD); // Private/deprecated
		engine->RegisterObjectMethod("jjPARTICLESTRING", "::string get_text() const", JJ_METHOD(jjPARTICLESTRING, get_text));
		engine->RegisterObjectMethod("jjPARTICLESTRING", "void set_text(::string)", JJ_METHOD(jjPARTICLESTRING, set_text));
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLESTRING string", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLESNOW", 9, asOBJ_VALUE | asOBJ_POD); // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLESNOW", "uint8 frame", 0);
		engine->RegisterObjectProperty("jjPARTICLESNOW", "uint8 countup", 1);
		engine->RegisterObjectProperty("jjPARTICLESNOW", "uint8 countdown", 2);
		engine->RegisterObjectProperty("jjPARTICLESNOW", "uint16 frameBase", 3);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLESNOW snow", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLERAIN", 9, asOBJ_VALUE | asOBJ_POD); // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLERAIN", "uint8 frame", 0);
		engine->RegisterObjectProperty("jjPARTICLERAIN", "uint16 frameBase", 1);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLERAIN rain", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLELEAF", 9, asOBJ_VALUE | asOBJ_POD); // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLELEAF", "uint8 frame", 0);
		engine->RegisterObjectProperty("jjPARTICLELEAF", "uint8 countup", 1);
		engine->RegisterObjectProperty("jjPARTICLELEAF", "bool noclip", 2);
		engine->RegisterObjectProperty("jjPARTICLELEAF", "uint8 height", 3);
		engine->RegisterObjectProperty("jjPARTICLELEAF", "uint16 frameBase", 4);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLELEAF leaf", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLEFLOWER", 9, asOBJ_VALUE | asOBJ_POD); // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLEFLOWER", "uint8 size", 0);
		engine->RegisterObjectProperty("jjPARTICLEFLOWER", "uint8 color", 1);
		engine->RegisterObjectProperty("jjPARTICLEFLOWER", "uint8 angle", 2);
		engine->RegisterObjectProperty("jjPARTICLEFLOWER", "int8 angularSpeed", 3);
		engine->RegisterObjectProperty("jjPARTICLEFLOWER", "uint8 petals", 4);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLEFLOWER flower", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLESTAR", 9, asOBJ_VALUE | asOBJ_POD); // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLESTAR", "uint8 size", 0);
		engine->RegisterObjectProperty("jjPARTICLESTAR", "uint8 color", 1);
		engine->RegisterObjectProperty("jjPARTICLESTAR", "uint8 angle", 2);
		engine->RegisterObjectProperty("jjPARTICLESTAR", "int8 angularSpeed", 3);
		engine->RegisterObjectProperty("jjPARTICLESTAR", "uint8 frame", 4);
		engine->RegisterObjectProperty("jjPARTICLESTAR", "uint8 colorChangeCounter", 5);
		engine->RegisterObjectProperty("jjPARTICLESTAR", "uint8 colorChangeInterval", 6);
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLESTAR star", asOFFSET(jjPARTICLE, GENERIC));
		engine->RegisterObjectType("jjPARTICLETILE", 9, asOBJ_VALUE | asOBJ_POD); // Private/deprecated
		engine->RegisterObjectProperty("jjPARTICLETILE", "uint8 quadrant", 0);
		engine->RegisterObjectMethod("jjPARTICLETILE", "uint16 get_tileID() const", JJ_METHOD(jjPARTICLETILE, get_tileID));
		engine->RegisterObjectMethod("jjPARTICLETILE", "uint16 set_tileID(uint16)", JJ_METHOD(jjPARTICLETILE, set_tileID));
		engine->RegisterObjectProperty("jjPARTICLE", "jjPARTICLETILE tile", asOFFSET(jjPARTICLE, GENERIC));
		// TODO
		/*engine->RegisterObjectType("jjCONTROLPOINT", sizeof(_controlPoint), asOBJ_REF | asOBJ_NOCOUNT);
		engine->RegisterGlobalFunction("const jjCONTROLPOINT@ get_jjControlPoints(int)", JJ_FN(getControlPoint));
		engine->RegisterObjectProperty("jjCONTROLPOINT", "const string name", asOFFSET(_controlPoint, name));
		engine->RegisterObjectProperty("jjCONTROLPOINT", "const int xTile", asOFFSET(_controlPoint, xTile));
		engine->RegisterObjectProperty("jjCONTROLPOINT", "const int yTile", asOFFSET(_controlPoint, yTile));
		engine->RegisterObjectProperty("jjCONTROLPOINT", "const int direction", asOFFSET(_controlPoint, direction));
		engine->RegisterObjectProperty("jjCONTROLPOINT", "const TEAM::Color controlTeam", asOFFSET(_controlPoint, controlTeam));
		engine->RegisterObjectMethod("jjCONTROLPOINT", "float get_xPos() const", AS_OBJ_FLOAT_GETTER(_controlPoint, pos.x), asCALL_CDECL_OBJLAST);
		engine->RegisterObjectMethod("jjCONTROLPOINT", "float get_yPos() const", AS_OBJ_FLOAT_GETTER(_controlPoint, pos.y), asCALL_CDECL_OBJLAST);*/

		engine->RegisterObjectType("jjSTREAM", sizeof(jjSTREAM), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjSTREAM", asBEHAVE_FACTORY, "jjSTREAM@ f()", JJ_FN(jjSTREAM::Create));
		engine->RegisterObjectBehaviour("jjSTREAM", asBEHAVE_FACTORY, "jjSTREAM@ f(const ::string &in filename)", JJ_FN(jjSTREAM::CreateFromFile));
		engine->RegisterObjectBehaviour("jjSTREAM", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjSTREAM, AddRef));
		engine->RegisterObjectBehaviour("jjSTREAM", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjSTREAM, Release));
		engine->RegisterObjectMethod("jjSTREAM", "jjSTREAM& opAssign(const jjSTREAM &in)", JJ_METHODPR(jjSTREAM, operator=, (const jjSTREAM& other), jjSTREAM&));
		engine->RegisterObjectMethod("jjSTREAM", "uint getSize() const", JJ_METHOD(jjSTREAM, getSize));
		engine->RegisterObjectMethod("jjSTREAM", "bool isEmpty() const", JJ_METHOD(jjSTREAM, isEmpty));
		engine->RegisterObjectMethod("jjSTREAM", "bool save(const ::string &in filename) const", JJ_METHOD(jjSTREAM, save));

		engine->RegisterObjectMethod("jjSTREAM", "void clear()", JJ_METHOD(jjSTREAM, clear));
		engine->RegisterObjectMethod("jjSTREAM", "bool discard(uint count)", JJ_METHOD(jjSTREAM, discard));
		engine->RegisterObjectMethod("jjSTREAM", "bool write(const ::string &in value)", JJ_METHODPR(jjSTREAM, write, (const String&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool write(const jjSTREAM &in value)", JJ_METHODPR(jjSTREAM, write, (const jjSTREAM&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool get(::string &out value, uint count = 1)", JJ_METHODPR(jjSTREAM, get, (String&, uint32_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool get(jjSTREAM &out value, uint count = 1)", JJ_METHODPR(jjSTREAM, get, (jjSTREAM&, uint32_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool getLine(::string &out value, const ::string &in delim = '\\n')", JJ_METHOD(jjSTREAM, getLine));

		engine->RegisterObjectMethod("jjSTREAM", "bool push(bool value)", JJ_METHODPR(jjSTREAM, push, (bool), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(uint8 value)", JJ_METHODPR(jjSTREAM, push, (uint8_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(int8 value)", JJ_METHODPR(jjSTREAM, push, (int8_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(uint16 value)", JJ_METHODPR(jjSTREAM, push, (uint16_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(int16 value)", JJ_METHODPR(jjSTREAM, push, (int16_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(uint32 value)", JJ_METHODPR(jjSTREAM, push, (uint32_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(int32 value)", JJ_METHODPR(jjSTREAM, push, (int32_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(uint64 value)", JJ_METHODPR(jjSTREAM, push, (uint64_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(int64 value)", JJ_METHODPR(jjSTREAM, push, (int64_t), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(float value)", JJ_METHODPR(jjSTREAM, push, (float), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(double value)", JJ_METHODPR(jjSTREAM, push, (double), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(const ::string &in value)", JJ_METHODPR(jjSTREAM, push, (const String&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool push(const jjSTREAM &in value)", JJ_METHODPR(jjSTREAM, push, (const jjSTREAM&), bool));

		engine->RegisterObjectMethod("jjSTREAM", "bool pop(bool &out value)", JJ_METHODPR(jjSTREAM, pop, (bool&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(uint8 &out value)", JJ_METHODPR(jjSTREAM, pop, (uint8_t&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(int8 &out value)", JJ_METHODPR(jjSTREAM, pop, (int64_t&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(uint16 &out value)", JJ_METHODPR(jjSTREAM, pop, (uint16_t&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(int16 &out value)", JJ_METHODPR(jjSTREAM, pop, (int16_t&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(uint32 &out value)", JJ_METHODPR(jjSTREAM, pop, (uint32_t&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(int32 &out value)", JJ_METHODPR(jjSTREAM, pop, (int32_t&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(uint64 &out value)", JJ_METHODPR(jjSTREAM, pop, (uint64_t&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(int64 &out value)", JJ_METHODPR(jjSTREAM, pop, (int64_t&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(float &out value)", JJ_METHODPR(jjSTREAM, pop, (float&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(double &out value)", JJ_METHODPR(jjSTREAM, pop, (double&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(::string &out value)", JJ_METHODPR(jjSTREAM, pop, (String&), bool));
		engine->RegisterObjectMethod("jjSTREAM", "bool pop(jjSTREAM &out value)", JJ_METHODPR(jjSTREAM, pop, (jjSTREAM&), bool));

		engine->RegisterGlobalFunction("bool jjSendPacket(const jjSTREAM &in packet, int toClientID = 0, uint toScriptModuleID = ::jjScriptModuleID)", JJ_FN(jjSendPacket));
		// TODO
		/*engine->RegisterGlobalFunction("bool jjTakeScreenshot(const string &in filename = '')", JJ_FN(requestScreenshot));
		engine->RegisterGlobalFunction("bool jjZlibCompress(const jjSTREAM &in input, jjSTREAM &out output)", JJ_FN(streamCompress));
		engine->RegisterGlobalFunction("bool jjZlibUncompress(const jjSTREAM &in input, jjSTREAM &out output, uint size)", JJ_FN(streamUncompress));
		engine->RegisterGlobalFunction("uint jjCRC32(const jjSTREAM &in input, uint crc = 0)", JJ_FN(streamCRC32));*/

		engine->RegisterObjectType("jjRNG", sizeof(jjRNG), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjRNG", asBEHAVE_FACTORY, "jjRNG@ f(uint64 seed = 5489)", JJ_FN(jjRNG::Create));
		engine->RegisterObjectBehaviour("jjRNG", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjRNG, AddRef));
		engine->RegisterObjectBehaviour("jjRNG", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjRNG, Release));
		engine->RegisterObjectMethod("jjRNG", "uint64 opCall()", JJ_METHOD(jjRNG, operator()));
		engine->RegisterObjectMethod("jjRNG", "jjRNG& opAssign(const jjRNG &in)", JJ_METHOD(jjRNG, operator=));
		engine->RegisterObjectMethod("jjRNG", "bool opEquals(const jjRNG &in) const", JJ_METHOD(jjRNG, operator==));
		engine->RegisterObjectMethod("jjRNG", "void seed(uint64 value = 5489)", JJ_METHOD(jjRNG, seed));
		engine->RegisterObjectMethod("jjRNG", "void discard(uint64 count = 1)", JJ_METHOD(jjRNG, discard));

		engine->RegisterInterface("jjPUBLICINTERFACE");
		engine->RegisterInterfaceMethod("jjPUBLICINTERFACE", "string getVersion() const");
		// TODO
		//engine->RegisterGlobalFunction("jjPUBLICINTERFACE@ jjGetPublicInterface(const string &in moduleName)", asFUNCTION(getPublicInterface), asCALL_CDECL);

		engine->RegisterObjectType("jjANIMFRAME", sizeof(jjANIMFRAME), asOBJ_REF /*| asOBJ_NOCOUNT*/);
		engine->RegisterObjectBehaviour("jjANIMFRAME", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjANIMFRAME, AddRef));
		engine->RegisterObjectBehaviour("jjANIMFRAME", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjANIMFRAME, Release));
		engine->RegisterGlobalFunction("jjANIMFRAME @get_jjAnimFrames(uint)", JJ_FN(jjANIMFRAME::get_jjAnimFrames));
		engine->RegisterObjectProperty("jjANIMFRAME", "int16 hotSpotX", asOFFSET(jjANIMFRAME, hotSpotX));
		engine->RegisterObjectProperty("jjANIMFRAME", "int16 hotSpotY", asOFFSET(jjANIMFRAME, hotSpotY));
		engine->RegisterObjectProperty("jjANIMFRAME", "int16 coldSpotX", asOFFSET(jjANIMFRAME, coldSpotX));
		engine->RegisterObjectProperty("jjANIMFRAME", "int16 coldSpotY", asOFFSET(jjANIMFRAME, coldSpotY));
		engine->RegisterObjectProperty("jjANIMFRAME", "int16 gunSpotX", asOFFSET(jjANIMFRAME, gunSpotX));
		engine->RegisterObjectProperty("jjANIMFRAME", "int16 gunSpotY", asOFFSET(jjANIMFRAME, gunSpotY));
		engine->RegisterObjectProperty("jjANIMFRAME", "const uint16 width", asOFFSET(jjANIMFRAME, width));
		engine->RegisterObjectProperty("jjANIMFRAME", "const uint16 height", asOFFSET(jjANIMFRAME, height));
		engine->RegisterObjectMethod("jjANIMFRAME", "jjANIMFRAME& opAssign(const jjANIMFRAME &in)", JJ_METHOD(jjANIMFRAME, operator=));
		engine->RegisterObjectMethod("jjANIMFRAME", "bool get_transparent() const", JJ_METHOD(jjANIMFRAME, get_transparent));
		engine->RegisterObjectMethod("jjANIMFRAME", "bool set_transparent(bool)", JJ_METHOD(jjANIMFRAME, set_transparent));
		engine->RegisterObjectMethod("jjANIMFRAME", "bool doesCollide(int xPos, int yPos, int direction, const jjANIMFRAME@ frame2, int xPos2, int yPos2, int direction2, bool always = false) const", JJ_METHOD(jjANIMFRAME, doesCollide));
		// Extended: jjTILE (JJ2+ 6.6d)
		engine->RegisterObjectType("jjTILE", sizeof(jjTILE), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjTILE", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjTILE, AddRef));
		engine->RegisterObjectBehaviour("jjTILE", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjTILE, Release));
		engine->RegisterObjectMethod("jjTILE", "uint8 get_fps() const", JJ_METHOD(jjTILE, get_fps));
		engine->RegisterObjectMethod("jjTILE", "uint8 set_fps(uint8)", JJ_METHOD(jjTILE, set_fps));
		engine->RegisterObjectProperty("jjTILE", "const uint16 tileID", asOFFSET(jjTILE, tileID));
		engine->RegisterObjectMethod("jjTILE", "array<uint16>@ getFrames() const", JJ_METHOD(jjTILE, getFrames));
		engine->RegisterObjectMethod("jjTILE", "bool setFrames(const array<uint16> &in frames, bool pingPong = false, uint16 wait = 0, uint16 randomWait = 0, uint16 pingPongWait = 0)", JJ_METHOD(jjTILE, setFrames));
		engine->RegisterGlobalFunction("const jjTILE@ get_jjTiles(uint16)", JJ_FN(jjTILE::get_jjTiles));
		engine->RegisterGlobalFunction("jjTILE@ get_jjAnimatedTiles(uint16)", JJ_FN(jjTILE::get_jjAnimatedTiles));

		engine->RegisterObjectType("jjANIMATION", sizeof(jjANIMATION), asOBJ_REF /*| asOBJ_NOCOUNT*/);
		engine->RegisterObjectBehaviour("jjANIMATION", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjANIMATION, AddRef));
		engine->RegisterObjectBehaviour("jjANIMATION", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjANIMATION, Release));
		engine->RegisterGlobalFunction("jjANIMATION @get_jjAnimations(uint)", JJ_FN(jjANIMATION::get_jjAnimations));
		engine->RegisterObjectProperty("jjANIMATION", "uint16 frameCount", asOFFSET(jjANIMATION, frameCount));
		engine->RegisterObjectProperty("jjANIMATION", "int16 fps", asOFFSET(jjANIMATION, fps));
		engine->RegisterObjectMethod("jjANIMATION", "uint get_firstFrame() const", JJ_METHOD(jjANIMATION, get_firstFrame));
		engine->RegisterObjectMethod("jjANIMATION", "uint set_firstFrame(uint)", JJ_METHOD(jjANIMATION, set_firstFrame));
		engine->RegisterObjectMethod("jjANIMATION", "uint opImplConv() const", JJ_METHOD(jjANIMATION, getAnimFirstFrame));
		engine->RegisterObjectMethod("jjANIMATION", "jjANIMATION& opAssign(const jjANIMATION &in)", JJ_METHOD(jjANIMATION, operator=));
		engine->RegisterObjectMethod("jjANIMATION", "bool save(const ::string &in filename, const jjPAL &in palette = jjPalette) const", JJ_METHOD(jjANIMATION, save));
		engine->RegisterObjectMethod("jjANIMATION", "bool load(const ::string &in filename, int hotSpotX, int hotSpotY, int coldSpotYOffset = 0, int firstFrameToOverwrite = -1)", JJ_METHOD(jjANIMATION, load));
		// Extended: saved as a GIF (as JJ2+), an animated PNG or an animated WebP, the extension made to match
		engine->RegisterObjectMethod("jjANIMATION", "bool save(const ::string &in filename, IMAGE::Format format, const jjPAL &in palette = jjPalette) const", JJ_METHOD(jjANIMATION, saveAs));

		engine->RegisterObjectType("jjANIMSET", sizeof(jjANIMSET), asOBJ_REF /*| asOBJ_NOCOUNT*/);
		engine->RegisterObjectBehaviour("jjANIMSET", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjANIMSET, AddRef));
		engine->RegisterObjectBehaviour("jjANIMSET", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjANIMSET, Release));
		engine->RegisterGlobalFunction("jjANIMSET @get_jjAnimSets(uint)", JJ_FN(jjANIMSET::get_jjAnimSets));
		engine->RegisterObjectMethod("jjANIMSET", "uint get_firstAnim() const", JJ_METHOD(jjANIMSET, get_firstAnim));
		engine->RegisterObjectMethod("jjANIMSET", "uint set_firstAnim(uint)", JJ_METHOD(jjANIMSET, set_firstAnim));
		engine->RegisterObjectMethod("jjANIMSET", "uint opImplConv() const", JJ_METHOD(jjANIMSET, convertAnimSetToUint));
		engine->RegisterObjectMethod("jjANIMSET", "jjANIMSET @load(uint fileSetID = 2048, const string &in filename = '', int firstAnimToOverwrite = -1, int firstFrameToOverwrite = -1)", JJ_METHOD(jjANIMSET, load));
		engine->RegisterObjectMethod("jjANIMSET", "jjANIMSET @allocate(const array<uint> &in frameCounts)", JJ_METHOD(jjANIMSET, allocate));

		engine->RegisterObjectMethod("jjCANVAS", "void drawString(int xPixel, int yPixel, const ::string &in text, const jjANIMATION &in animation, STRING::Mode mode = STRING::NORMAL, uint8 param = 0)", JJ_METHOD(jjCANVAS, drawString));
		engine->RegisterObjectMethod("jjCANVAS", "void drawString(int xPixel, int yPixel, const ::string &in text, const jjANIMATION &in animation, const jjTEXTAPPEARANCE &in appearance, uint8 param1 = 0, SPRITE::Mode spriteMode = SPRITE::PALSHIFT, uint8 param2 = 0)", JJ_METHOD(jjCANVAS, drawStringEx));
		engine->RegisterGlobalFunction("void jjDrawString(float xPixel, float yPixel, const ::string &in text, const jjANIMATION &in animation, STRING::Mode mode = STRING::NORMAL, uint8 param = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjCANVAS::jjDrawString));
		engine->RegisterGlobalFunction("void jjDrawString(float xPixel, float yPixel, const ::string &in text, const jjANIMATION &in animation, const jjTEXTAPPEARANCE &in appearance, uint8 param1 = 0, SPRITE::Mode spriteMode = SPRITE::PALSHIFT, uint8 param2 = 0, int8 layerZ = 4, uint8 layerXY = 4, int8 playerID = -1)", JJ_FN(jjCANVAS::jjDrawStringEx));
		engine->RegisterGlobalFunction("int jjGetStringWidth(const ::string &in text, const jjANIMATION &in animation, const jjTEXTAPPEARANCE &in style)", JJ_FN(jjCANVAS::jjGetStringWidth));

		// JJ2+ help pages (the Esc menu's "Help", filled in by onHelp): registered so scripts that make them compile
		engine->SetDefaultNamespace("HELP");
		engine->RegisterEnum("Image");
		engine->RegisterEnumValue("Image", "FLOATLEFT", 0);
		engine->RegisterEnumValue("Image", "FLOATRIGHT", 1);
		engine->RegisterEnumValue("Image", "TOPLEFT", 2);
		engine->RegisterEnumValue("Image", "TOPCENTER", 3);
		engine->RegisterEnumValue("Image", "TOPRIGHT", 4);
		engine->RegisterEnumValue("Image", "LEFT", 5);
		engine->RegisterEnumValue("Image", "RIGHT", 6);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectType("jjHELPPARAGRAPH", sizeof(jjHELPPARAGRAPH), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjHELPPARAGRAPH", asBEHAVE_FACTORY, "jjHELPPARAGRAPH@ f(const string &in text, const jjANIMFRAME@ image = null, HELP::Image position = HELP::FLOATLEFT, STRING::Size textSize = STRING::SMALL, STRING::Alignment textAlignment = STRING::LEFT)", JJ_FN(jjHELPPARAGRAPH::CreateWithFrame));
		engine->RegisterObjectBehaviour("jjHELPPARAGRAPH", asBEHAVE_FACTORY, "jjHELPPARAGRAPH@ f(const string &in text, const jjANIMATION@ image, HELP::Image position = HELP::FLOATLEFT, STRING::Size textSize = STRING::SMALL, STRING::Alignment textAlignment = STRING::LEFT)", JJ_FN(jjHELPPARAGRAPH::CreateWithAnimation));
		engine->RegisterObjectBehaviour("jjHELPPARAGRAPH", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjHELPPARAGRAPH, AddRef));
		engine->RegisterObjectBehaviour("jjHELPPARAGRAPH", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjHELPPARAGRAPH, Release));
		engine->RegisterObjectType("jjHELPPAGE", sizeof(jjHELPPAGE), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjHELPPAGE", asBEHAVE_FACTORY, "jjHELPPAGE@ f(const array<jjHELPPARAGRAPH@> &in paragraphs, const string &in tags, const string &in title = \"\")", JJ_FN(jjHELPPAGE::Create));
		engine->RegisterObjectBehaviour("jjHELPPAGE", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjHELPPAGE, AddRef));
		engine->RegisterObjectBehaviour("jjHELPPAGE", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjHELPPAGE, Release));
		engine->RegisterObjectMethod("jjHELPPAGE", "string get_tags() const property", JJ_METHOD(jjHELPPAGE, get_tags));

		engine->RegisterObjectType("jjLAYER", sizeof(jjLAYER), asOBJ_REF);

		engine->RegisterObjectType("jjPIXELMAP", sizeof(jjPIXELMAP), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_FACTORY, "jjPIXELMAP@ f(uint16 tileID = 0)", JJ_FN(jjPIXELMAP::CreateFromTile));
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_FACTORY, "jjPIXELMAP@ f(uint width, uint height)", JJ_FN(jjPIXELMAP::CreateFromSize));
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_FACTORY, "jjPIXELMAP@ f(const jjANIMFRAME@ animFrame)", JJ_FN(jjPIXELMAP::CreateFromFrame));
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_FACTORY, "jjPIXELMAP@ f(uint left, uint top, uint width, uint height, uint layer = 4)", JJ_FN(jjPIXELMAP::CreateFromLayer));
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_FACTORY, "jjPIXELMAP@ f(uint left, uint top, uint width, uint height, const jjLAYER &in layer)", JJ_FN(jjPIXELMAP::CreateFromLayerObject));
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_FACTORY, "jjPIXELMAP@ f(TEXTURE::Texture texture)", JJ_FN(jjPIXELMAP::CreateFromTexture));
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_FACTORY, "jjPIXELMAP@ f(const ::string &in filename, const jjPAL &in palette = jjPalette, uint8 threshold = 1)", JJ_FN(jjPIXELMAP::CreateFromFilename));
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjPIXELMAP, AddRef));
		engine->RegisterObjectBehaviour("jjPIXELMAP", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjPIXELMAP, Release));
		engine->RegisterObjectMethod("jjPIXELMAP", "uint8& opIndex(uint, uint)", JJ_METHOD(jjPIXELMAP, GetPixel));
		engine->RegisterObjectMethod("jjPIXELMAP", "const uint8& opIndex(uint, uint) const", JJ_METHOD(jjPIXELMAP, GetPixel));
		engine->RegisterObjectProperty("jjPIXELMAP", "const uint width", asOFFSET(jjPIXELMAP, width));
		engine->RegisterObjectProperty("jjPIXELMAP", "const uint height", asOFFSET(jjPIXELMAP, height));
		engine->RegisterObjectMethod("jjPIXELMAP", "bool save(uint16 tileID, bool hFlip = false) const", JJ_METHOD(jjPIXELMAP, saveToTile));
		engine->RegisterObjectMethod("jjPIXELMAP", "bool save(jjANIMFRAME@ frame) const", JJ_METHOD(jjPIXELMAP, saveToFrame));
		engine->RegisterObjectMethod("jjPIXELMAP", "bool save(const ::string &in filename, const jjPAL &in palette = jjPalette) const", JJ_METHOD(jjPIXELMAP, saveToFile));
		// Extended: saved as a GIF, a PNG (index 0 transparent) or a WebP, the extension made to match
		engine->RegisterObjectMethod("jjPIXELMAP", "bool save(const ::string &in filename, IMAGE::Format format, const jjPAL &in palette = jjPalette) const", JJ_METHOD(jjPIXELMAP, saveToFileAs));
		// TODO
		engine->RegisterObjectMethod("jjPIXELMAP", "bool makeTexture(jjLAYER@+ layer = null)", JJ_METHOD(jjPIXELMAP, saveToTexture));
		engine->RegisterObjectMethod("jjPIXELMAP", "jjPIXELMAP& crop(uint, uint, uint, uint)", JJ_METHOD(jjPIXELMAP, crop));
		engine->RegisterObjectMethod("jjPIXELMAP", "jjPIXELMAP& addBorders(int, int, int, int, uint8 = 0)", JJ_METHOD(jjPIXELMAP, addBorders));
		engine->RegisterObjectMethod("jjPIXELMAP", "jjPIXELMAP& flip(SPRITE::Direction)", JJ_METHOD(jjPIXELMAP, flip));
		engine->RegisterObjectMethod("jjPIXELMAP", "jjPIXELMAP& rotate()", JJ_METHOD(jjPIXELMAP, rotate));
		engine->RegisterObjectMethod("jjPIXELMAP", "jjPIXELMAP& recolor(const array<uint8> &in)", JJ_METHOD(jjPIXELMAP, recolor));
		engine->RegisterObjectMethod("jjPIXELMAP", "jjPIXELMAP& resize(uint, uint)", JJ_METHOD(jjPIXELMAP, resize));
		engine->RegisterObjectMethod("jjPIXELMAP", "jjPIXELMAP& trim(uint &out, uint &out, uint &out, uint &out, uint8 = 0)", JJ_METHOD(jjPIXELMAP, trimOut));
		engine->RegisterObjectMethod("jjPIXELMAP", "jjPIXELMAP& trim(uint8 = 0)", JJ_METHOD(jjPIXELMAP, trim));

		engine->RegisterObjectMethod("jjANIMSET", "jjANIMSET @load(const jjPIXELMAP &in, uint frameWidth, uint frameHeight, uint frameSpacingX = 0, uint frameSpacingY = 0, uint startX = 0, uint startY = 0, const array<int> &in coldSpotYOffsets = array<int>(), int firstAnimToOverwrite = -1, int firstFrameToOverwrite = -1)", JJ_METHOD(jjANIMSET, loadFromPixelMap));

		engine->RegisterObjectType("jjMASKMAP", sizeof(jjMASKMAP), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjMASKMAP", asBEHAVE_FACTORY, "jjMASKMAP@ f(bool filled = false)", JJ_FN(jjMASKMAP::CreateFromBool));
		engine->RegisterObjectBehaviour("jjMASKMAP", asBEHAVE_FACTORY, "jjMASKMAP@ f(uint16 tileID)", JJ_FN(jjMASKMAP::CreateFromTile));
		engine->RegisterObjectBehaviour("jjMASKMAP", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjMASKMAP, AddRef));
		engine->RegisterObjectBehaviour("jjMASKMAP", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjMASKMAP, Release));
		engine->RegisterObjectMethod("jjMASKMAP", "bool& opIndex(uint, uint)", JJ_METHOD(jjMASKMAP, GetPixel));
		engine->RegisterObjectMethod("jjMASKMAP", "const bool& opIndex(uint, uint) const", JJ_METHOD(jjMASKMAP, GetPixel));
		engine->RegisterObjectMethod("jjMASKMAP", "bool save(uint16 tileID, bool hFlip = false) const", JJ_METHOD(jjMASKMAP, save));

		engine->RegisterObjectBehaviour("jjLAYER", asBEHAVE_FACTORY, "jjLAYER@ f(uint layerWidth, uint layerHeight)", JJ_FN(jjLAYER::CreateFromSize));
		engine->RegisterObjectBehaviour("jjLAYER", asBEHAVE_FACTORY, "jjLAYER@ f(const jjLAYER &in layer)", JJ_FN(jjLAYER::CreateCopy));
		engine->RegisterObjectBehaviour("jjLAYER", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjLAYER, AddRef));
		engine->RegisterObjectBehaviour("jjLAYER", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjLAYER, Release));
		engine->RegisterGlobalFunction("jjLAYER @get_jjLayers(int)", JJ_FN(jjLAYER::get_jjLayers));
		engine->RegisterObjectProperty("jjLAYER", "const int width", asOFFSET(jjLAYER, width));
		engine->RegisterObjectProperty("jjLAYER", "const int widthReal", asOFFSET(jjLAYER, widthReal));
		engine->RegisterObjectProperty("jjLAYER", "const int widthRounded", asOFFSET(jjLAYER, widthRounded));
		engine->RegisterObjectProperty("jjLAYER", "const int height", asOFFSET(jjLAYER, height));
		engine->RegisterObjectProperty("jjLAYER", "float xSpeed", asOFFSET(jjLAYER, xSpeed));
		engine->RegisterObjectProperty("jjLAYER", "float ySpeed", asOFFSET(jjLAYER, ySpeed));
		engine->RegisterObjectProperty("jjLAYER", "float xAutoSpeed", asOFFSET(jjLAYER, xAutoSpeed));
		engine->RegisterObjectProperty("jjLAYER", "float yAutoSpeed", asOFFSET(jjLAYER, yAutoSpeed));
		engine->RegisterObjectProperty("jjLAYER", "float xOffset", asOFFSET(jjLAYER, xOffset));
		engine->RegisterObjectProperty("jjLAYER", "float yOffset", asOFFSET(jjLAYER, yOffset));
		engine->RegisterObjectProperty("jjLAYER", "float xInnerSpeed", asOFFSET(jjLAYER, xInnerSpeed));
		engine->RegisterObjectProperty("jjLAYER", "float yInnerSpeed", asOFFSET(jjLAYER, yInnerSpeed));
		engine->RegisterObjectProperty("jjLAYER", "float xInnerAutoSpeed", asOFFSET(jjLAYER, xInnerAutoSpeed));
		engine->RegisterObjectProperty("jjLAYER", "float yInnerAutoSpeed", asOFFSET(jjLAYER, yInnerAutoSpeed));
		engine->RegisterObjectMethod("jjLAYER", "SPRITE::Mode get_spriteMode() const", JJ_METHOD(jjLAYER, get_spriteMode));
		engine->RegisterObjectMethod("jjLAYER", "SPRITE::Mode set_spriteMode(SPRITE::Mode)", JJ_METHOD(jjLAYER, set_spriteMode));
		engine->RegisterObjectMethod("jjLAYER", "uint8 get_spriteParam() const", JJ_METHOD(jjLAYER, get_spriteParam));
		engine->RegisterObjectMethod("jjLAYER", "uint8 set_spriteParam(uint8)", JJ_METHOD(jjLAYER, set_spriteParam));

		engine->RegisterObjectMethod("jjLAYER", "void setXSpeed(float newspeed, bool newSpeedIsAnAutoSpeed)", JJ_METHOD(jjLAYER, setXSpeed));
		engine->RegisterObjectMethod("jjLAYER", "void setYSpeed(float newspeed, bool newSpeedIsAnAutoSpeed)", JJ_METHOD(jjLAYER, setYSpeed));
		engine->RegisterObjectMethod("jjLAYER", "float getXPosition(const jjPLAYER &in play) const", JJ_METHOD(jjLAYER, getXPosition));
		engine->RegisterObjectMethod("jjLAYER", "float getYPosition(const jjPLAYER &in play) const", JJ_METHOD(jjLAYER, getYPosition));

		// Extended: kept for the script, not drawn yet
		engine->SetDefaultNamespace("SURFACE");
		engine->RegisterEnum("Surface");
		engine->RegisterEnumValue("Surface", "UNTEXTURED", 0);
		engine->RegisterEnumValue("Surface", "LEGACY", 1);
		engine->RegisterEnumValue("Surface", "FULLSCREEN", 2);
		engine->RegisterEnumValue("Surface", "INNERWINDOW", 3);
		engine->RegisterEnumValue("Surface", "INNERLAYER", 4);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectProperty("jjLAYER", "SURFACE::Surface textureSurface", asOFFSET(jjLAYER, textureSurface));
		// As JJ2+ 6.6d, every style is a view of the same settings block of the layer
		engine->RegisterObjectType("jjLAYERWARPHORIZON", sizeof(jjLayerTextureParams), asOBJ_VALUE | asOBJ_POD | asGetTypeTraits<jjLayerTextureParams>());
		engine->RegisterObjectProperty("jjLAYERWARPHORIZON", "float fadePositionX", asOFFSET(jjLayerTextureParams, x));
		engine->RegisterObjectProperty("jjLAYERWARPHORIZON", "float fadePositionY", asOFFSET(jjLayerTextureParams, y));
		engine->RegisterObjectProperty("jjLAYERWARPHORIZON", "bool fade", asOFFSET(jjLayerTextureParams, fade));
		engine->RegisterObjectProperty("jjLAYERWARPHORIZON", "bool stars", asOFFSET(jjLayerTextureParams, option));
		engine->RegisterObjectProperty("jjLAYERWARPHORIZON", "uint8 _red", asOFFSET(jjLayerTextureParams, red));
		engine->RegisterObjectProperty("jjLAYERWARPHORIZON", "uint8 _green", asOFFSET(jjLayerTextureParams, green));
		engine->RegisterObjectProperty("jjLAYERWARPHORIZON", "uint8 _blue", asOFFSET(jjLayerTextureParams, blue));
		engine->RegisterObjectMethod("jjLAYERWARPHORIZON", "jjPALCOLOR getFadeColor() const", JJ_METHOD(jjLayerTextureParams, getFadeColor));
		engine->RegisterObjectMethod("jjLAYERWARPHORIZON", "void setFadeColor(jjPALCOLOR)", JJ_METHOD(jjLayerTextureParams, setFadeColor));
		engine->RegisterObjectProperty("jjLAYER", "jjLAYERWARPHORIZON warpHorizon", asOFFSET(jjLAYER, textureParams));
		engine->RegisterObjectType("jjLAYERTUNNEL", sizeof(jjLayerTextureParams), asOBJ_VALUE | asOBJ_POD | asGetTypeTraits<jjLayerTextureParams>());
		engine->RegisterObjectProperty("jjLAYERTUNNEL", "float fadePositionX", asOFFSET(jjLayerTextureParams, x));
		engine->RegisterObjectProperty("jjLAYERTUNNEL", "float fadePositionY", asOFFSET(jjLayerTextureParams, y));
		engine->RegisterObjectProperty("jjLAYERTUNNEL", "bool fade", asOFFSET(jjLayerTextureParams, fade));
		engine->RegisterObjectProperty("jjLAYERTUNNEL", "bool spiral", asOFFSET(jjLayerTextureParams, option));
		engine->RegisterObjectProperty("jjLAYERTUNNEL", "uint8 _red", asOFFSET(jjLayerTextureParams, red));
		engine->RegisterObjectProperty("jjLAYERTUNNEL", "uint8 _green", asOFFSET(jjLayerTextureParams, green));
		engine->RegisterObjectProperty("jjLAYERTUNNEL", "uint8 _blue", asOFFSET(jjLayerTextureParams, blue));
		engine->RegisterObjectMethod("jjLAYERTUNNEL", "jjPALCOLOR getFadeColor() const", JJ_METHOD(jjLayerTextureParams, getFadeColor));
		engine->RegisterObjectMethod("jjLAYERTUNNEL", "void setFadeColor(jjPALCOLOR)", JJ_METHOD(jjLayerTextureParams, setFadeColor));
		engine->RegisterObjectProperty("jjLAYER", "jjLAYERTUNNEL tunnel", asOFFSET(jjLAYER, textureParams));
		engine->RegisterObjectType("jjLAYERCYLINDER", sizeof(jjLayerTextureParams), asOBJ_VALUE | asOBJ_POD | asGetTypeTraits<jjLayerTextureParams>());
		engine->RegisterObjectProperty("jjLAYERCYLINDER", "float fadePositionX", asOFFSET(jjLayerTextureParams, x));
		engine->RegisterObjectProperty("jjLAYERCYLINDER", "float fadePositionY", asOFFSET(jjLayerTextureParams, y));
		engine->RegisterObjectProperty("jjLAYERCYLINDER", "bool fade", asOFFSET(jjLayerTextureParams, fade));
		engine->RegisterObjectProperty("jjLAYERCYLINDER", "bool halfSize", asOFFSET(jjLayerTextureParams, option));
		engine->RegisterObjectProperty("jjLAYERCYLINDER", "uint8 _red", asOFFSET(jjLayerTextureParams, red));
		engine->RegisterObjectProperty("jjLAYERCYLINDER", "uint8 _green", asOFFSET(jjLayerTextureParams, green));
		engine->RegisterObjectProperty("jjLAYERCYLINDER", "uint8 _blue", asOFFSET(jjLayerTextureParams, blue));
		engine->RegisterObjectMethod("jjLAYERCYLINDER", "jjPALCOLOR getFadeColor() const", JJ_METHOD(jjLayerTextureParams, getFadeColor));
		engine->RegisterObjectMethod("jjLAYERCYLINDER", "void setFadeColor(jjPALCOLOR)", JJ_METHOD(jjLayerTextureParams, setFadeColor));
		engine->RegisterObjectProperty("jjLAYER", "jjLAYERCYLINDER cylinder", asOFFSET(jjLAYER, textureParams));
		engine->RegisterObjectType("jjLAYERMENU", sizeof(jjLayerTextureParams), asOBJ_VALUE | asOBJ_POD | asGetTypeTraits<jjLayerTextureParams>());
		engine->RegisterObjectProperty("jjLAYERMENU", "float pivotX", asOFFSET(jjLayerTextureParams, x));
		engine->RegisterObjectProperty("jjLAYERMENU", "float pivotY", asOFFSET(jjLayerTextureParams, y));
		engine->RegisterObjectProperty("jjLAYERMENU", "uint8 palrow16", asOFFSET(jjLayerTextureParams, red));
		engine->RegisterObjectProperty("jjLAYERMENU", "uint8 palrow32", asOFFSET(jjLayerTextureParams, green));
		engine->RegisterObjectProperty("jjLAYERMENU", "uint8 palrow256", asOFFSET(jjLayerTextureParams, blue));
		engine->RegisterObjectProperty("jjLAYERMENU", "bool lightToDark", asOFFSET(jjLayerTextureParams, option));
		engine->RegisterObjectProperty("jjLAYER", "jjLAYERMENU menu", asOFFSET(jjLAYER, textureParams));
		engine->RegisterObjectType("jjLAYERTILEMENU", sizeof(jjLayerTextureParams), asOBJ_VALUE | asOBJ_POD | asGetTypeTraits<jjLayerTextureParams>());
		engine->RegisterObjectProperty("jjLAYERTILEMENU", "float pivotX", asOFFSET(jjLayerTextureParams, x));
		engine->RegisterObjectProperty("jjLAYERTILEMENU", "float pivotY", asOFFSET(jjLayerTextureParams, y));
		engine->RegisterObjectProperty("jjLAYERTILEMENU", "bool fullSize", asOFFSET(jjLayerTextureParams, option));
		engine->RegisterObjectProperty("jjLAYER", "jjLAYERTILEMENU tileMenu", asOFFSET(jjLAYER, textureParams));
		engine->RegisterObjectType("jjLAYERWAVE", sizeof(jjLayerTextureParams), asOBJ_VALUE | asOBJ_POD | asGetTypeTraits<jjLayerTextureParams>());
		engine->RegisterObjectProperty("jjLAYERWAVE", "float amplitudeX", asOFFSET(jjLayerTextureParams, x));
		engine->RegisterObjectProperty("jjLAYERWAVE", "float amplitudeY", asOFFSET(jjLayerTextureParams, y));
		engine->RegisterObjectProperty("jjLAYERWAVE", "uint8 wavelengthX", asOFFSET(jjLayerTextureParams, red));
		engine->RegisterObjectProperty("jjLAYERWAVE", "uint8 wavelengthY", asOFFSET(jjLayerTextureParams, green));
		engine->RegisterObjectProperty("jjLAYERWAVE", "int8 waveSpeed", asOFFSET(jjLayerTextureParams, blue));
		engine->RegisterObjectProperty("jjLAYERWAVE", "bool distortionAngle", asOFFSET(jjLayerTextureParams, option));
		engine->RegisterObjectProperty("jjLAYER", "jjLAYERWAVE wave", asOFFSET(jjLAYER, textureParams));
		engine->RegisterObjectType("jjLAYERREFLECTION", sizeof(jjLayerTextureParams), asOBJ_VALUE | asOBJ_POD | asGetTypeTraits<jjLayerTextureParams>());
		engine->RegisterObjectProperty("jjLAYERREFLECTION", "float fadePositionX", asOFFSET(jjLayerTextureParams, x));
		engine->RegisterObjectProperty("jjLAYERREFLECTION", "float top", asOFFSET(jjLayerTextureParams, y));
		engine->RegisterObjectProperty("jjLAYERREFLECTION", "uint8 tintOpacity", asOFFSET(jjLayerTextureParams, red));
		engine->RegisterObjectProperty("jjLAYERREFLECTION", "uint8 distance", asOFFSET(jjLayerTextureParams, green));
		engine->RegisterObjectProperty("jjLAYERREFLECTION", "uint8 distortion", asOFFSET(jjLayerTextureParams, blue));
		engine->RegisterObjectProperty("jjLAYERREFLECTION", "bool blur", asOFFSET(jjLayerTextureParams, option));
		engine->RegisterObjectProperty("jjLAYERREFLECTION", "uint8 tintColor", asOFFSET(jjLayerTextureParams, fade));
		engine->RegisterObjectProperty("jjLAYER", "jjLAYERREFLECTION reflection", asOFFSET(jjLAYER, textureParams));

		engine->RegisterObjectMethod("jjLAYER", "TEXTURE::Style get_textureStyle() const", JJ_METHOD(jjLAYER, GetTextureMode));
		engine->RegisterObjectMethod("jjLAYER", "void set_textureStyle(TEXTURE::Style)", JJ_METHOD(jjLAYER, SetTextureMode));
		engine->RegisterObjectMethod("jjLAYER", "TEXTURE::Texture get_texture() const", JJ_METHOD(jjLAYER, GetTexture));
		engine->RegisterObjectMethod("jjLAYER", "void set_texture(TEXTURE::Texture)", JJ_METHOD(jjLAYER, SetTexture));

		engine->RegisterObjectProperty("jjLAYER", "int rotationAngle", asOFFSET(jjLAYER, rotationAngle));
		engine->RegisterObjectProperty("jjLAYER", "int rotationRadiusMultiplier", asOFFSET(jjLAYER, rotationRadiusMultiplier));
		engine->RegisterObjectProperty("jjLAYER", "bool tileHeight", asOFFSET(jjLAYER, tileHeight));
		engine->RegisterObjectProperty("jjLAYER", "bool tileWidth", asOFFSET(jjLAYER, tileWidth));
		engine->RegisterObjectProperty("jjLAYER", "bool limitVisibleRegion", asOFFSET(jjLAYER, limitVisibleRegion));
		engine->RegisterObjectProperty("jjLAYER", "const bool hasTileMap", asOFFSET(jjLAYER, hasTileMap));
		engine->RegisterObjectProperty("jjLAYER", "bool hasTiles", asOFFSET(jjLAYER, hasTiles));
		engine->RegisterGlobalFunction("array<jjLAYER@>@ jjLayerOrderGet()", JJ_FN(jjLAYER::jjLayerOrderGet));
		engine->RegisterGlobalFunction("bool jjLayerOrderSet(const array<jjLAYER@> &in order)", JJ_FN(jjLAYER::jjLayerOrderSet));
		engine->RegisterGlobalFunction("array<jjLAYER@>@ jjLayersFromLevel(const string &in filename, const array<uint> &in layerIDs, int tileIDAdjustmentFactor = 0)", JJ_FN(jjLAYER::jjLayersFromLevel));
		engine->RegisterGlobalFunction("bool jjTilesFromTileset(const string &in filename, uint firstTileID, uint tileCount, const array<uint8>@ paletteColorMapping = null)", JJ_FN(jjLAYER::jjTilesFromTileset));

		engine->SetDefaultNamespace("LAYERSPEEDMODEL");
		engine->RegisterEnum("LayerSpeedModel");
		engine->RegisterEnumValue("LayerSpeedModel", "NORMAL", 0);
		engine->RegisterEnumValue("LayerSpeedModel", "LAYER8", 1);
		engine->RegisterEnumValue("LayerSpeedModel", "BOTHSPEEDS", 2);
		engine->RegisterEnumValue("LayerSpeedModel", "FROMSTART", 3);
		engine->RegisterEnumValue("LayerSpeedModel", "FITLEVEL", 4);
		engine->RegisterEnumValue("LayerSpeedModel", "SPEEDMULTIPLIERS", 5);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectProperty("jjLAYER", "LAYERSPEEDMODEL::LayerSpeedModel xSpeedModel", asOFFSET(jjLAYER, SpeedModeX));
		engine->RegisterObjectProperty("jjLAYER", "LAYERSPEEDMODEL::LayerSpeedModel ySpeedModel", asOFFSET(jjLAYER, SpeedModeY));

		// TODO
		/*engine->SetDefaultNamespace("SURFACE");
		engine->RegisterEnum("Surface");
		engine->RegisterEnumValue("Surface", "UNTEXTURED", jjLAYER::TextureSurfaceStyles::Untextured);
		engine->RegisterEnumValue("Surface", "LEGACY", jjLAYER::TextureSurfaceStyles::Legacy);
		engine->RegisterEnumValue("Surface", "FULLSCREEN", jjLAYER::TextureSurfaceStyles::FullScreen);
		engine->RegisterEnumValue("Surface", "INNERWINDOW", jjLAYER::TextureSurfaceStyles::InnerWindow);
		engine->RegisterEnumValue("Surface", "INNERLAYER", jjLAYER::TextureSurfaceStyles::InnerLayer);
		engine->SetDefaultNamespace("");
		engine->RegisterObjectMethod("jjLAYER", "SURFACE::Surface get_textureSurface() const", JJ_METHOD(jjLAYER, GetTextureSurface));
		engine->RegisterObjectMethod("jjLAYER", "void set_textureSurface(SURFACE::Surface)", JJ_METHOD(jjLAYER, SetTextureSurface));

		engine->RegisterObjectType("jjTILE", sizeof(jjTILE), asOBJ_REF);
		engine->RegisterObjectBehaviour("jjTILE", asBEHAVE_ADDREF, "void f()", JJ_METHOD(jjTILE, addRef));
		engine->RegisterObjectBehaviour("jjTILE", asBEHAVE_RELEASE, "void f()", JJ_METHOD(jjTILE, release));
		engine->RegisterObjectMethod("jjTILE", "array<uint16>@ getFrames() const", JJ_METHOD(jjTILE, getFrames));
		engine->RegisterObjectMethod("jjTILE", "bool setFrames(const array<uint16> &in frames, bool pingPong = false, uint16 wait = 0, uint16 randomWait = 0, uint16 pingPongWait = 0)", JJ_METHOD(jjTILE, setFrames));
		engine->RegisterObjectMethod("jjTILE", "uint8 get_fps() const", JJ_METHOD(jjTILE, getFPS));
		engine->RegisterObjectMethod("jjTILE", "void set_fps(uint8)", JJ_METHOD(jjTILE, setFPS));
		engine->RegisterObjectMethod("jjTILE", "uint16 get_tileID() const", JJ_METHOD(jjTILE, getTileID));

		engine->RegisterGlobalFunction("const jjTILE@ get_jjTiles(uint16)", JJ_FN(jjTILE::getTile));
		engine->RegisterGlobalFunction("jjTILE@ get_jjAnimatedTiles(uint16)", JJ_FN(jjTILE::getAnimatedTile));*/

		engine->RegisterGlobalFunction("uint16 jjGetStaticTile(uint16 tileID)", JJ_FN(jjGetStaticTile));
		engine->RegisterGlobalFunction("uint16 jjTileGet(uint8 layer, int xTile, int yTile)", JJ_FN(jjTileGet));
		engine->RegisterGlobalFunction("uint16 jjTileSet(uint8 layer, int xTile, int yTile, uint16 newTile)", JJ_FN(jjTileSet));
		engine->RegisterGlobalFunction("void jjGenerateSettableTileArea(uint8 layer, int xTile, int yTile, int width, int height)", JJ_FN(jjGenerateSettableTileArea));
		engine->RegisterObjectMethod("jjLAYER", "uint16 tileGet(int xTile, int yTile) const", JJ_METHOD(jjLAYER, tileGet));
		engine->RegisterObjectMethod("jjLAYER", "uint16 tileSet(int xTile, int yTile, uint16 newTile)", JJ_METHOD(jjLAYER, tileSet));
		engine->RegisterObjectMethod("jjLAYER", "void generateSettableTileArea(int xTile, int yTile, int width, int height)", JJ_METHOD(jjLAYER, generateSettableTileArea));
		engine->RegisterObjectMethod("jjLAYER", "void generateSettableTileArea()", JJ_METHOD(jjLAYER, generateSettableTileAreaAll));

		engine->RegisterGlobalFunction("bool jjMaskedPixel(int xPixel, int yPixel)", JJ_FN(jjMaskedPixel));
		engine->RegisterGlobalFunction("bool jjMaskedPixel(int xPixel, int yPixel, uint8 layer)", JJ_FN(jjMaskedPixelLayer));
		engine->RegisterObjectMethod("jjLAYER", "bool maskedPixel(int xPixel, int yPixel) const", JJ_METHOD(jjLAYER, maskedPixel));
		engine->RegisterGlobalFunction("bool jjMaskedHLine(int xPixel, int lineLength, int yPixel)", JJ_FN(jjMaskedHLine));
		engine->RegisterGlobalFunction("bool jjMaskedHLine(int xPixel, int lineLength, int yPixel, uint8 layer)", JJ_FN(jjMaskedHLineLayer));
		engine->RegisterObjectMethod("jjLAYER", "bool maskedHLine(int xPixel, int lineLength, int yPixel) const", JJ_METHOD(jjLAYER, maskedHLine));
		engine->RegisterGlobalFunction("bool jjMaskedVLine(int xPixel, int yPixel, int lineLength)", JJ_FN(jjMaskedVLine));
		engine->RegisterGlobalFunction("bool jjMaskedVLine(int xPixel, int yPixel, int lineLength,uint8 layer)", JJ_FN(jjMaskedVLineLayer));
		engine->RegisterObjectMethod("jjLAYER", "bool maskedVLine(int xPixel, int yPixel, int lineLength) const", JJ_METHOD(jjLAYER, maskedVLine));
		engine->RegisterObjectMethod("jjLAYER", "int maskedTopVLine(int xPixel, int yPixel, int lineLength) const", JJ_METHOD(jjLAYER, maskedTopVLine));
		engine->RegisterGlobalProperty("uint8 jjEventAtLastMaskedPixel", &eventAtLastMaskedPixel);
		engine->RegisterGlobalFunction("bool jjZlibCompress(const jjSTREAM &in input, jjSTREAM &out output)", JJ_FN(jjZlibCompress));
		engine->RegisterGlobalFunction("bool jjZlibUncompress(const jjSTREAM &in input, jjSTREAM &out output, uint size)", JJ_FN(jjZlibUncompress));
		engine->RegisterGlobalFunction("uint jjCRC32(const jjSTREAM &in input, uint crc = 0)", JJ_FN(jjCRC32));
		engine->RegisterGlobalFunction("bool closeTo(float, float, float = 0.00001f)", JJ_FN(closeToFloat));
		engine->RegisterGlobalFunction("bool closeTo(double, double, double = 0.0000000001)", JJ_FN(closeToDouble));
		engine->RegisterGlobalFunction("int jjMaskedTopVLine(int xPixel, int yPixel, int lineLength)", JJ_FN(jjMaskedTopVLine));
		engine->RegisterGlobalFunction("int jjMaskedTopVLine(int xPixel, int yPixel, int lineLength,uint8 layer)", JJ_FN(jjMaskedTopVLineLayer));
		//engine->RegisterObjectMethod("jjLAYER", "int maskedTopVLine(int xPixel,int yPixel, int lineLength) const", asMETHOD(jjLAYER, CheckVLine), asCALL_THISCALL);
		//engine->RegisterGlobalProperty("uint8 jjEventAtLastMaskedPixel", tileAttr);

		engine->RegisterGlobalFunction("void jjSetModPosition(int order, int row, bool reset)", JJ_FN(jjSetModPosition));
		engine->RegisterGlobalFunction("void jjSlideModChannelVolume(int channel, float volume, int milliseconds)", JJ_FN(jjSlideModChannelVolume));
		engine->RegisterGlobalFunction("int jjGetModOrder()", JJ_FN(jjGetModOrder));
		engine->RegisterGlobalFunction("int jjGetModRow()", JJ_FN(jjGetModRow));
		engine->RegisterGlobalFunction("int jjGetModTempo()", JJ_FN(jjGetModTempo));
		engine->RegisterGlobalFunction("void jjSetModTempo(uint8 tempo)", JJ_FN(jjSetModTempo));
		engine->RegisterGlobalFunction("int jjGetModSpeed()", JJ_FN(jjGetModSpeed));
		engine->RegisterGlobalFunction("void jjSetModSpeed(uint8 speed)", JJ_FN(jjSetModSpeed));

		// TODO
		engine->RegisterObjectType("jjPLAYERDRAW", sizeof(jjPLAYERDRAW), asOBJ_REF | asOBJ_NOCOUNT);
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool name", asOFFSET(jjPLAYERDRAW, name));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool sprite", asOFFSET(jjPLAYERDRAW, sprite));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool sugarRush", asOFFSET(jjPLAYERDRAW, sugarRush));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool gunFlash", asOFFSET(jjPLAYERDRAW, gunFlash));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool invincibility", asOFFSET(jjPLAYERDRAW,invincibility));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool trail", asOFFSET(jjPLAYERDRAW, trail));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool morphingExplosions", asOFFSET(jjPLAYERDRAW, morphingExplosions));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool airboardBouncingMotion", asOFFSET(jjPLAYERDRAW, airboardBouncingMotion));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "bool airboardPuff", asOFFSET(jjPLAYERDRAW, airboardPuff));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "SPRITE::Mode spriteMode", asOFFSET(jjPLAYERDRAW, spriteMode));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "uint8 spriteParam", asOFFSET(jjPLAYERDRAW, spriteParam));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "LIGHT::Type lightType", asOFFSET(jjPLAYERDRAW, lightType));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "int8 light", asOFFSET(jjPLAYERDRAW, light));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "int layer", asOFFSET(jjPLAYERDRAW, layer));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "uint curFrame", asOFFSET(jjPLAYERDRAW, curFrame));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "int angle", asOFFSET(jjPLAYERDRAW, angle));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "float xOffset", asOFFSET(jjPLAYERDRAW, xOffset));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "float yOffset", asOFFSET(jjPLAYERDRAW, yOffset));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "float xScale", asOFFSET(jjPLAYERDRAW, xScale));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "float yScale", asOFFSET(jjPLAYERDRAW, yScale));
		engine->RegisterObjectProperty("jjPLAYERDRAW", "TEAM::Color flag", asOFFSET(jjPLAYERDRAW, flag));
		engine->RegisterObjectMethod("jjPLAYERDRAW", "bool get_shield(SHIELD::Shield) const", JJ_METHOD(jjPLAYERDRAW, get_shield));
		engine->RegisterObjectMethod("jjPLAYERDRAW", "bool set_shield(SHIELD::Shield, bool)", JJ_METHOD(jjPLAYERDRAW, set_shield));
		engine->RegisterObjectMethod("jjPLAYERDRAW", "jjPLAYER@ get_player() const", JJ_METHOD(jjPLAYERDRAW, get_player));

		engine->SetDefaultNamespace("STATE");
		engine->RegisterEnumValue("State", "START", sSTART);
		engine->RegisterEnumValue("State", "SLEEP", sSLEEP);
		engine->RegisterEnumValue("State", "WAKE", sWAKE);
		engine->RegisterEnumValue("State", "KILL", sKILL);
		engine->RegisterEnumValue("State", "DEACTIVATE", sDEACTIVATE);
		engine->RegisterEnumValue("State", "WALK", sWALK);
		engine->RegisterEnumValue("State", "JUMP", sJUMP);
		engine->RegisterEnumValue("State", "FIRE", sFIRE);
		engine->RegisterEnumValue("State", "FLY", sFLY);
		engine->RegisterEnumValue("State", "BOUNCE", sBOUNCE);
		engine->RegisterEnumValue("State", "EXPLODE", sEXPLODE);
		engine->RegisterEnumValue("State", "ROCKETFLY", sROCKETFLY);
		engine->RegisterEnumValue("State", "STILL", sSTILL);
		engine->RegisterEnumValue("State", "FLOAT", sFLOAT);
		engine->RegisterEnumValue("State", "HIT", sHIT);
		engine->RegisterEnumValue("State", "SPRING", sSPRING);
		engine->RegisterEnumValue("State", "ACTION", sACTION);
		engine->RegisterEnumValue("State", "DONE", sDONE);
		engine->RegisterEnumValue("State", "PUSH", sPUSH);
		engine->RegisterEnumValue("State", "FALL", sFALL);
		engine->RegisterEnumValue("State", "FLOATFALL", sFLOATFALL);
		engine->RegisterEnumValue("State", "CIRCLE", sCIRCLE);
		engine->RegisterEnumValue("State", "ATTACK", sATTACK);
		engine->RegisterEnumValue("State", "FREEZE", sFREEZE);
		engine->RegisterEnumValue("State", "FADEIN", sFADEIN);
		engine->RegisterEnumValue("State", "FADEOUT", sFADEOUT);
		engine->RegisterEnumValue("State", "HIDE", sHIDE);
		engine->RegisterEnumValue("State", "TURN", sTURN);
		engine->RegisterEnumValue("State", "IDLE", sIDLE);
		engine->RegisterEnumValue("State", "EXTRA", sEXTRA);
		engine->RegisterEnumValue("State", "STOP", sSTOP);
		engine->RegisterEnumValue("State", "WAIT", sWAIT);
		engine->RegisterEnumValue("State", "LAND", sLAND);
		engine->RegisterEnumValue("State", "DELAYEDSTART", sDELAYEDSTART);
		engine->RegisterEnumValue("State", "ROTATE", sROTATE);
		engine->RegisterEnumValue("State", "DUCK", sDUCK);

		engine->SetDefaultNamespace("SOUND");
		engine->RegisterEnumValue("Sample", "AMMO_BLUB1", sAMMO_BLUB1);
		engine->RegisterEnumValue("Sample", "AMMO_BLUB2", sAMMO_BLUB2);
		engine->RegisterEnumValue("Sample", "AMMO_BMP1", sAMMO_BMP1);
		engine->RegisterEnumValue("Sample", "AMMO_BMP2", sAMMO_BMP2);
		engine->RegisterEnumValue("Sample", "AMMO_BMP3", sAMMO_BMP3);
		engine->RegisterEnumValue("Sample", "AMMO_BMP4", sAMMO_BMP4);
		engine->RegisterEnumValue("Sample", "AMMO_BMP5", sAMMO_BMP5);
		engine->RegisterEnumValue("Sample", "AMMO_BMP6", sAMMO_BMP6);
		engine->RegisterEnumValue("Sample", "AMMO_BOEM1", sAMMO_BOEM1);
		engine->RegisterEnumValue("Sample", "AMMO_BUL1", sAMMO_BUL1);
		engine->RegisterEnumValue("Sample", "AMMO_BULFL1", sAMMO_BULFL1);
		engine->RegisterEnumValue("Sample", "AMMO_BULFL2", sAMMO_BULFL2);
		engine->RegisterEnumValue("Sample", "AMMO_BULFL3", sAMMO_BULFL3);
		engine->RegisterEnumValue("Sample", "AMMO_FIREGUN1A", sAMMO_FIREGUN1A);
		engine->RegisterEnumValue("Sample", "AMMO_FIREGUN2A", sAMMO_FIREGUN2A);
		engine->RegisterEnumValue("Sample", "AMMO_FUMP", sAMMO_FUMP);
		engine->RegisterEnumValue("Sample", "AMMO_GUN1", sAMMO_GUN1);
		engine->RegisterEnumValue("Sample", "AMMO_GUN2", sAMMO_GUN2);
		engine->RegisterEnumValue("Sample", "AMMO_GUN3PLOP", sAMMO_GUN3PLOP);
		engine->RegisterEnumValue("Sample", "AMMO_GUNFLP", sAMMO_GUNFLP);
		engine->RegisterEnumValue("Sample", "AMMO_GUNFLP1", sAMMO_GUNFLP1);
		engine->RegisterEnumValue("Sample", "AMMO_GUNFLP2", sAMMO_GUNFLP2);
		engine->RegisterEnumValue("Sample", "AMMO_GUNFLP3", sAMMO_GUNFLP3);
		engine->RegisterEnumValue("Sample", "AMMO_GUNFLP4", sAMMO_GUNFLP4);
		engine->RegisterEnumValue("Sample", "AMMO_GUNFLPL", sAMMO_GUNFLPL);
		engine->RegisterEnumValue("Sample", "AMMO_GUNJAZZ", sAMMO_GUNJAZZ);
		engine->RegisterEnumValue("Sample", "AMMO_GUNVELOCITY", sAMMO_GUNVELOCITY);
		engine->RegisterEnumValue("Sample", "AMMO_ICEGUN", sAMMO_ICEGUN);
		engine->RegisterEnumValue("Sample", "AMMO_ICEGUN2", sAMMO_ICEGUN2);
		engine->RegisterEnumValue("Sample", "AMMO_ICEGUNPU", sAMMO_ICEGUNPU);
		engine->RegisterEnumValue("Sample", "AMMO_ICEPU1", sAMMO_ICEPU1);
		engine->RegisterEnumValue("Sample", "AMMO_ICEPU2", sAMMO_ICEPU2);
		engine->RegisterEnumValue("Sample", "AMMO_ICEPU3", sAMMO_ICEPU3);
		engine->RegisterEnumValue("Sample", "AMMO_ICEPU4", sAMMO_ICEPU4);
		engine->RegisterEnumValue("Sample", "AMMO_LASER", sAMMO_LASER);
		engine->RegisterEnumValue("Sample", "AMMO_LASER2", sAMMO_LASER2);
		engine->RegisterEnumValue("Sample", "AMMO_LASER3", sAMMO_LASER3);
		engine->RegisterEnumValue("Sample", "AMMO_LAZRAYS", sAMMO_LAZRAYS);
		engine->RegisterEnumValue("Sample", "AMMO_MISSILE", sAMMO_MISSILE);
		engine->RegisterEnumValue("Sample", "AMMO_SPZBL1", sAMMO_SPZBL1);
		engine->RegisterEnumValue("Sample", "AMMO_SPZBL2", sAMMO_SPZBL2);
		engine->RegisterEnumValue("Sample", "AMMO_SPZBL3", sAMMO_SPZBL3);
		engine->RegisterEnumValue("Sample", "BAT_BATFLY1", sBAT_BATFLY1);
		engine->RegisterEnumValue("Sample", "BILSBOSS_BILLAPPEAR", sBILSBOSS_BILLAPPEAR);
		engine->RegisterEnumValue("Sample", "BILSBOSS_FINGERSNAP", sBILSBOSS_FINGERSNAP);
		engine->RegisterEnumValue("Sample", "BILSBOSS_FIRE", sBILSBOSS_FIRE);
		engine->RegisterEnumValue("Sample", "BILSBOSS_FIRESTART", sBILSBOSS_FIRESTART);
		engine->RegisterEnumValue("Sample", "BILSBOSS_SCARY3", sBILSBOSS_SCARY3);
		engine->RegisterEnumValue("Sample", "BILSBOSS_THUNDER", sBILSBOSS_THUNDER);
		engine->RegisterEnumValue("Sample", "BILSBOSS_ZIP", sBILSBOSS_ZIP);
		engine->RegisterEnumValue("Sample", "BONUS_BONUS1", sBONUS_BONUS1);
		engine->RegisterEnumValue("Sample", "BONUS_BONUSBLUB", sBONUS_BONUSBLUB);
		engine->RegisterEnumValue("Sample", "BUBBA_BUBBABOUNCE1", sBUBBA_BUBBABOUNCE1);
		engine->RegisterEnumValue("Sample", "BUBBA_BUBBABOUNCE2", sBUBBA_BUBBABOUNCE2);
		engine->RegisterEnumValue("Sample", "BUBBA_BUBBAEXPLO", sBUBBA_BUBBAEXPLO);
		engine->RegisterEnumValue("Sample", "BUBBA_FROG2", sBUBBA_FROG2);
		engine->RegisterEnumValue("Sample", "BUBBA_FROG3", sBUBBA_FROG3);
		engine->RegisterEnumValue("Sample", "BUBBA_FROG4", sBUBBA_FROG4);
		engine->RegisterEnumValue("Sample", "BUBBA_FROG5", sBUBBA_FROG5);
		engine->RegisterEnumValue("Sample", "BUBBA_SNEEZE2", sBUBBA_SNEEZE2);
		engine->RegisterEnumValue("Sample", "BUBBA_TORNADOATTACK2", sBUBBA_TORNADOATTACK2);
		engine->RegisterEnumValue("Sample", "BUMBEE_BEELOOP", sBUMBEE_BEELOOP);
		engine->RegisterEnumValue("Sample", "CATERPIL_RIDOE", sCATERPIL_RIDOE);
		engine->RegisterEnumValue("Sample", "COMMON_AIRBOARD", sCOMMON_AIRBOARD);
		engine->RegisterEnumValue("Sample", "COMMON_AIRBTURN", sCOMMON_AIRBTURN);
		engine->RegisterEnumValue("Sample", "COMMON_AIRBTURN2", sCOMMON_AIRBTURN2);
		engine->RegisterEnumValue("Sample", "COMMON_BASE1", sCOMMON_BASE1);
		engine->RegisterEnumValue("Sample", "COMMON_BELL_FIRE", sCOMMON_BELL_FIRE);
		engine->RegisterEnumValue("Sample", "COMMON_BELL_FIRE2", sCOMMON_BELL_FIRE2);
		engine->RegisterEnumValue("Sample", "COMMON_BENZIN1", sCOMMON_BENZIN1);
		engine->RegisterEnumValue("Sample", "COMMON_BIRDFLY", sCOMMON_BIRDFLY);
		engine->RegisterEnumValue("Sample", "COMMON_BIRDFLY2", sCOMMON_BIRDFLY2);
		engine->RegisterEnumValue("Sample", "COMMON_BLOKPLOP", sCOMMON_BLOKPLOP);
		engine->RegisterEnumValue("Sample", "COMMON_BLUB1", sCOMMON_BLUB1);
		engine->RegisterEnumValue("Sample", "COMMON_BUBBLGN1", sCOMMON_BUBBLGN1);
		engine->RegisterEnumValue("Sample", "COMMON_BURN", sCOMMON_BURN);
		engine->RegisterEnumValue("Sample", "COMMON_BURNIN", sCOMMON_BURNIN);
		engine->RegisterEnumValue("Sample", "COMMON_CANSPS", sCOMMON_CANSPS);
		engine->RegisterEnumValue("Sample", "COMMON_CLOCK", sCOMMON_CLOCK);
		engine->RegisterEnumValue("Sample", "COMMON_COIN", sCOMMON_COIN);
		engine->RegisterEnumValue("Sample", "COMMON_COLLAPS", sCOMMON_COLLAPS);
		engine->RegisterEnumValue("Sample", "COMMON_CUP", sCOMMON_CUP);
		engine->RegisterEnumValue("Sample", "COMMON_DAMPED1", sCOMMON_DAMPED1);
		engine->RegisterEnumValue("Sample", "COMMON_DOWN", sCOMMON_DOWN);
		engine->RegisterEnumValue("Sample", "COMMON_DOWNFL2", sCOMMON_DOWNFL2);
		engine->RegisterEnumValue("Sample", "COMMON_DRINKSPAZZ1", sCOMMON_DRINKSPAZZ1);
		engine->RegisterEnumValue("Sample", "COMMON_DRINKSPAZZ2", sCOMMON_DRINKSPAZZ2);
		engine->RegisterEnumValue("Sample", "COMMON_DRINKSPAZZ3", sCOMMON_DRINKSPAZZ3);
		engine->RegisterEnumValue("Sample", "COMMON_DRINKSPAZZ4", sCOMMON_DRINKSPAZZ4);
		engine->RegisterEnumValue("Sample", "COMMON_EAT1", sCOMMON_EAT1);
		engine->RegisterEnumValue("Sample", "COMMON_EAT2", sCOMMON_EAT2);
		engine->RegisterEnumValue("Sample", "COMMON_EAT3", sCOMMON_EAT3);
		engine->RegisterEnumValue("Sample", "COMMON_EAT4", sCOMMON_EAT4);
		engine->RegisterEnumValue("Sample", "COMMON_ELECTRIC1", sCOMMON_ELECTRIC1);
		engine->RegisterEnumValue("Sample", "COMMON_ELECTRIC2", sCOMMON_ELECTRIC2);
		engine->RegisterEnumValue("Sample", "COMMON_ELECTRICHIT", sCOMMON_ELECTRICHIT);
		engine->RegisterEnumValue("Sample", "COMMON_EXPL_TNT", sCOMMON_EXPL_TNT);
		engine->RegisterEnumValue("Sample", "COMMON_EXPSM1", sCOMMON_EXPSM1);
		engine->RegisterEnumValue("Sample", "COMMON_FLAMER", sCOMMON_FLAMER);
		engine->RegisterEnumValue("Sample", "COMMON_FLAP", sCOMMON_FLAP);
		engine->RegisterEnumValue("Sample", "COMMON_FOEW1", sCOMMON_FOEW1);
		engine->RegisterEnumValue("Sample", "COMMON_FOEW2", sCOMMON_FOEW2);
		engine->RegisterEnumValue("Sample", "COMMON_FOEW3", sCOMMON_FOEW3);
		engine->RegisterEnumValue("Sample", "COMMON_FOEW4", sCOMMON_FOEW4);
		engine->RegisterEnumValue("Sample", "COMMON_FOEW5", sCOMMON_FOEW5);
		engine->RegisterEnumValue("Sample", "COMMON_GEMSMSH1", sCOMMON_GEMSMSH1);
		engine->RegisterEnumValue("Sample", "COMMON_GLASS2", sCOMMON_GLASS2);
		engine->RegisterEnumValue("Sample", "COMMON_GUNSM1", sCOMMON_GUNSM1);
		engine->RegisterEnumValue("Sample", "COMMON_HARP1", sCOMMON_HARP1);
		engine->RegisterEnumValue("Sample", "COMMON_HEAD", sCOMMON_HEAD);
		engine->RegisterEnumValue("Sample", "COMMON_HELI1", sCOMMON_HELI1);
		engine->RegisterEnumValue("Sample", "COMMON_HIBELL", sCOMMON_HIBELL);
		engine->RegisterEnumValue("Sample", "COMMON_HOLYFLUT", sCOMMON_HOLYFLUT);
		engine->RegisterEnumValue("Sample", "COMMON_HORN1", sCOMMON_HORN1);
		engine->RegisterEnumValue("Sample", "COMMON_ICECRUSH", sCOMMON_ICECRUSH);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT1", sCOMMON_IMPACT1);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT2", sCOMMON_IMPACT2);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT3", sCOMMON_IMPACT3);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT4", sCOMMON_IMPACT4);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT5", sCOMMON_IMPACT5);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT6", sCOMMON_IMPACT6);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT7", sCOMMON_IMPACT7);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT8", sCOMMON_IMPACT8);
		engine->RegisterEnumValue("Sample", "COMMON_IMPACT9", sCOMMON_IMPACT9);
		engine->RegisterEnumValue("Sample", "COMMON_ITEMTRE", sCOMMON_ITEMTRE);
		engine->RegisterEnumValue("Sample", "COMMON_JUMP", sCOMMON_JUMP);
		engine->RegisterEnumValue("Sample", "COMMON_JUMP2", sCOMMON_JUMP2);
		engine->RegisterEnumValue("Sample", "COMMON_LAND", sCOMMON_LAND);
		engine->RegisterEnumValue("Sample", "COMMON_LAND1", sCOMMON_LAND1);
		engine->RegisterEnumValue("Sample", "COMMON_LAND2", sCOMMON_LAND2);
		engine->RegisterEnumValue("Sample", "COMMON_LANDCAN1", sCOMMON_LANDCAN1);
		engine->RegisterEnumValue("Sample", "COMMON_LANDCAN2", sCOMMON_LANDCAN2);
		engine->RegisterEnumValue("Sample", "COMMON_LANDPOP", sCOMMON_LANDPOP);
		engine->RegisterEnumValue("Sample", "COMMON_LOADJAZZ", sCOMMON_LOADJAZZ);
		engine->RegisterEnumValue("Sample", "COMMON_LOADSPAZ", sCOMMON_LOADSPAZ);
		engine->RegisterEnumValue("Sample", "COMMON_METALHIT", sCOMMON_METALHIT);
		engine->RegisterEnumValue("Sample", "COMMON_MONITOR", sCOMMON_MONITOR);
		engine->RegisterEnumValue("Sample", "COMMON_NOCOIN", sCOMMON_NOCOIN);
		engine->RegisterEnumValue("Sample", "COMMON_PICKUP1", sCOMMON_PICKUP1);
		engine->RegisterEnumValue("Sample", "COMMON_PICKUPW1", sCOMMON_PICKUPW1);
		engine->RegisterEnumValue("Sample", "COMMON_PISTOL1", sCOMMON_PISTOL1);
		engine->RegisterEnumValue("Sample", "COMMON_PLOOP1", sCOMMON_PLOOP1);
		engine->RegisterEnumValue("Sample", "COMMON_PLOP1", sCOMMON_PLOP1);
		engine->RegisterEnumValue("Sample", "COMMON_PLOP2", sCOMMON_PLOP2);
		engine->RegisterEnumValue("Sample", "COMMON_PLOP3", sCOMMON_PLOP3);
		engine->RegisterEnumValue("Sample", "COMMON_PLOP4", sCOMMON_PLOP4);
		engine->RegisterEnumValue("Sample", "COMMON_PLOPKORK", sCOMMON_PLOPKORK);
		engine->RegisterEnumValue("Sample", "COMMON_PREEXPL1", sCOMMON_PREEXPL1);
		engine->RegisterEnumValue("Sample", "COMMON_PREHELI", sCOMMON_PREHELI);
		engine->RegisterEnumValue("Sample", "COMMON_REVUP", sCOMMON_REVUP);
		engine->RegisterEnumValue("Sample", "COMMON_RINGGUN", sCOMMON_RINGGUN);
		engine->RegisterEnumValue("Sample", "COMMON_RINGGUN2", sCOMMON_RINGGUN2);
		engine->RegisterEnumValue("Sample", "COMMON_SHIELD1", sCOMMON_SHIELD1);
		engine->RegisterEnumValue("Sample", "COMMON_SHIELD4", sCOMMON_SHIELD4);
		engine->RegisterEnumValue("Sample", "COMMON_SHIELD_ELEC", sCOMMON_SHIELD_ELEC);
		engine->RegisterEnumValue("Sample", "COMMON_SHLDOF3", sCOMMON_SHLDOF3);
		engine->RegisterEnumValue("Sample", "COMMON_SLIP", sCOMMON_SLIP);
		engine->RegisterEnumValue("Sample", "COMMON_SMASH", sCOMMON_SMASH);
		engine->RegisterEnumValue("Sample", "COMMON_SPLAT1", sCOMMON_SPLAT1);
		engine->RegisterEnumValue("Sample", "COMMON_SPLAT2", sCOMMON_SPLAT2);
		engine->RegisterEnumValue("Sample", "COMMON_SPLAT3", sCOMMON_SPLAT3);
		engine->RegisterEnumValue("Sample", "COMMON_SPLAT4", sCOMMON_SPLAT4);
		engine->RegisterEnumValue("Sample", "COMMON_SPLUT", sCOMMON_SPLUT);
		engine->RegisterEnumValue("Sample", "COMMON_SPRING1", sCOMMON_SPRING1);
		engine->RegisterEnumValue("Sample", "COMMON_STEAM", sCOMMON_STEAM);
		engine->RegisterEnumValue("Sample", "COMMON_STEP", sCOMMON_STEP);
		engine->RegisterEnumValue("Sample", "COMMON_STRETCH", sCOMMON_STRETCH);
		engine->RegisterEnumValue("Sample", "COMMON_SWISH1", sCOMMON_SWISH1);
		engine->RegisterEnumValue("Sample", "COMMON_SWISH2", sCOMMON_SWISH2);
		engine->RegisterEnumValue("Sample", "COMMON_SWISH3", sCOMMON_SWISH3);
		engine->RegisterEnumValue("Sample", "COMMON_SWISH4", sCOMMON_SWISH4);
		engine->RegisterEnumValue("Sample", "COMMON_SWISH5", sCOMMON_SWISH5);
		engine->RegisterEnumValue("Sample", "COMMON_SWISH6", sCOMMON_SWISH6);
		engine->RegisterEnumValue("Sample", "COMMON_SWISH7", sCOMMON_SWISH7);
		engine->RegisterEnumValue("Sample", "COMMON_SWISH8", sCOMMON_SWISH8);
		engine->RegisterEnumValue("Sample", "COMMON_TELPORT1", sCOMMON_TELPORT1);
		engine->RegisterEnumValue("Sample", "COMMON_TELPORT2", sCOMMON_TELPORT2);
		engine->RegisterEnumValue("Sample", "COMMON_UP", sCOMMON_UP);
		engine->RegisterEnumValue("Sample", "COMMON_WATER", sCOMMON_WATER);
		engine->RegisterEnumValue("Sample", "COMMON_WOOD1", sCOMMON_WOOD1);
		engine->RegisterEnumValue("Sample", "DEMON_RUN", sDEMON_RUN);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_DRAGONFIRE", sDEVILDEVAN_DRAGONFIRE);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_FLAP", sDEVILDEVAN_FLAP);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_FROG4", sDEVILDEVAN_FROG4);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_JUMPUP", sDEVILDEVAN_JUMPUP);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_LAUGH", sDEVILDEVAN_LAUGH);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_PHASER2", sDEVILDEVAN_PHASER2);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_STRECH2", sDEVILDEVAN_STRECH2);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_STRECHTAIL", sDEVILDEVAN_STRECHTAIL);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_STRETCH1", sDEVILDEVAN_STRETCH1);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_STRETCH3", sDEVILDEVAN_STRETCH3);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_VANISH1", sDEVILDEVAN_VANISH1);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_WHISTLEDESCENDING2", sDEVILDEVAN_WHISTLEDESCENDING2);
		engine->RegisterEnumValue("Sample", "DEVILDEVAN_WINGSOUT", sDEVILDEVAN_WINGSOUT);
		engine->RegisterEnumValue("Sample", "DOG_AGRESSIV", sDOG_AGRESSIV);
		engine->RegisterEnumValue("Sample", "DOG_SNIF1", sDOG_SNIF1);
		engine->RegisterEnumValue("Sample", "DOG_WAF1", sDOG_WAF1);
		engine->RegisterEnumValue("Sample", "DOG_WAF2", sDOG_WAF2);
		engine->RegisterEnumValue("Sample", "DOG_WAF3", sDOG_WAF3);
		engine->RegisterEnumValue("Sample", "DRAGFLY_BEELOOP", sDRAGFLY_BEELOOP);
		engine->RegisterEnumValue("Sample", "ENDING_OHTHANK", sENDING_OHTHANK);
		engine->RegisterEnumValue("Sample", "ENDTUNEJAZZ_TUNE", sENDTUNEJAZZ_TUNE);
		engine->RegisterEnumValue("Sample", "ENDTUNELORI_CAKE", sENDTUNELORI_CAKE);
		engine->RegisterEnumValue("Sample", "ENDTUNESPAZ_TUNE", sENDTUNESPAZ_TUNE);
		engine->RegisterEnumValue("Sample", "EPICLOGO_EPIC1", sEPICLOGO_EPIC1);
		engine->RegisterEnumValue("Sample", "EPICLOGO_EPIC2", sEPICLOGO_EPIC2);
		engine->RegisterEnumValue("Sample", "EVA_KISS1", sEVA_KISS1);
		engine->RegisterEnumValue("Sample", "EVA_KISS2", sEVA_KISS2);
		engine->RegisterEnumValue("Sample", "EVA_KISS3", sEVA_KISS3);
		engine->RegisterEnumValue("Sample", "EVA_KISS4", sEVA_KISS4);
		engine->RegisterEnumValue("Sample", "FAN_FAN", sFAN_FAN);
		engine->RegisterEnumValue("Sample", "FATCHK_HIT1", sFATCHK_HIT1);
		engine->RegisterEnumValue("Sample", "FATCHK_HIT2", sFATCHK_HIT2);
		engine->RegisterEnumValue("Sample", "FATCHK_HIT3", sFATCHK_HIT3);
		engine->RegisterEnumValue("Sample", "FENCER_FENCE1", sFENCER_FENCE1);
		engine->RegisterEnumValue("Sample", "FROG_FROG", sFROG_FROG);
		engine->RegisterEnumValue("Sample", "FROG_FROG1", sFROG_FROG1);
		engine->RegisterEnumValue("Sample", "FROG_FROG2", sFROG_FROG2);
		engine->RegisterEnumValue("Sample", "FROG_FROG3", sFROG_FROG3);
		engine->RegisterEnumValue("Sample", "FROG_FROG4", sFROG_FROG4);
		engine->RegisterEnumValue("Sample", "FROG_FROG5", sFROG_FROG5);
		engine->RegisterEnumValue("Sample", "FROG_JAZZ2FROG", sFROG_JAZZ2FROG);
		engine->RegisterEnumValue("Sample", "FROG_TONG", sFROG_TONG);
		engine->RegisterEnumValue("Sample", "GLOVE_HIT", sGLOVE_HIT);
		engine->RegisterEnumValue("Sample", "HATTER_CUP", sHATTER_CUP);
		engine->RegisterEnumValue("Sample", "HATTER_HAT", sHATTER_HAT);
		engine->RegisterEnumValue("Sample", "HATTER_PTOEI", sHATTER_PTOEI);
		engine->RegisterEnumValue("Sample", "HATTER_SPLIN", sHATTER_SPLIN);
		engine->RegisterEnumValue("Sample", "HATTER_SPLOUT", sHATTER_SPLOUT);
		engine->RegisterEnumValue("Sample", "INTRO_BLOW", sINTRO_BLOW);
		engine->RegisterEnumValue("Sample", "INTRO_BOEM1", sINTRO_BOEM1);
		engine->RegisterEnumValue("Sample", "INTRO_BOEM2", sINTRO_BOEM2);
		engine->RegisterEnumValue("Sample", "INTRO_BRAKE", sINTRO_BRAKE);
		engine->RegisterEnumValue("Sample", "INTRO_END", sINTRO_END);
		engine->RegisterEnumValue("Sample", "INTRO_GRAB", sINTRO_GRAB);
		engine->RegisterEnumValue("Sample", "INTRO_GREN1", sINTRO_GREN1);
		engine->RegisterEnumValue("Sample", "INTRO_GREN2", sINTRO_GREN2);
		engine->RegisterEnumValue("Sample", "INTRO_GREN3", sINTRO_GREN3);
		engine->RegisterEnumValue("Sample", "INTRO_GUNM0", sINTRO_GUNM0);
		engine->RegisterEnumValue("Sample", "INTRO_GUNM1", sINTRO_GUNM1);
		engine->RegisterEnumValue("Sample", "INTRO_GUNM2", sINTRO_GUNM2);
		engine->RegisterEnumValue("Sample", "INTRO_HELI", sINTRO_HELI);
		engine->RegisterEnumValue("Sample", "INTRO_HITSPAZ", sINTRO_HITSPAZ);
		engine->RegisterEnumValue("Sample", "INTRO_HITTURT", sINTRO_HITTURT);
		engine->RegisterEnumValue("Sample", "INTRO_IFEEL", sINTRO_IFEEL);
		engine->RegisterEnumValue("Sample", "INTRO_INHALE", sINTRO_INHALE);
		engine->RegisterEnumValue("Sample", "INTRO_INSECT", sINTRO_INSECT);
		engine->RegisterEnumValue("Sample", "INTRO_KATROL", sINTRO_KATROL);
		engine->RegisterEnumValue("Sample", "INTRO_LAND", sINTRO_LAND);
		engine->RegisterEnumValue("Sample", "INTRO_MONSTER", sINTRO_MONSTER);
		engine->RegisterEnumValue("Sample", "INTRO_MONSTER2", sINTRO_MONSTER2);
		engine->RegisterEnumValue("Sample", "INTRO_ROCK", sINTRO_ROCK);
		engine->RegisterEnumValue("Sample", "INTRO_ROPE1", sINTRO_ROPE1);
		engine->RegisterEnumValue("Sample", "INTRO_ROPE2", sINTRO_ROPE2);
		engine->RegisterEnumValue("Sample", "INTRO_RUN", sINTRO_RUN);
		engine->RegisterEnumValue("Sample", "INTRO_SHOT1", sINTRO_SHOT1);
		engine->RegisterEnumValue("Sample", "INTRO_SHOTGRN", sINTRO_SHOTGRN);
		engine->RegisterEnumValue("Sample", "INTRO_SKI", sINTRO_SKI);
		engine->RegisterEnumValue("Sample", "INTRO_STRING", sINTRO_STRING);
		engine->RegisterEnumValue("Sample", "INTRO_SWISH1", sINTRO_SWISH1);
		engine->RegisterEnumValue("Sample", "INTRO_SWISH2", sINTRO_SWISH2);
		engine->RegisterEnumValue("Sample", "INTRO_SWISH3", sINTRO_SWISH3);
		engine->RegisterEnumValue("Sample", "INTRO_SWISH4", sINTRO_SWISH4);
		engine->RegisterEnumValue("Sample", "INTRO_UHTURT", sINTRO_UHTURT);
		engine->RegisterEnumValue("Sample", "INTRO_UP1", sINTRO_UP1);
		engine->RegisterEnumValue("Sample", "INTRO_UP2", sINTRO_UP2);
		engine->RegisterEnumValue("Sample", "INTRO_WIND_01", sINTRO_WIND_01);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_BALANCE", sJAZZSOUNDS_BALANCE);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_HEY1", sJAZZSOUNDS_HEY1);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_HEY2", sJAZZSOUNDS_HEY2);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_HEY3", sJAZZSOUNDS_HEY3);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_HEY4", sJAZZSOUNDS_HEY4);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_IDLE", sJAZZSOUNDS_IDLE);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_JAZZV1", sJAZZSOUNDS_JAZZV1);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_JAZZV2", sJAZZSOUNDS_JAZZV2);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_JAZZV3", sJAZZSOUNDS_JAZZV3);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_JAZZV4", sJAZZSOUNDS_JAZZV4);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_JUMMY", sJAZZSOUNDS_JUMMY);
		engine->RegisterEnumValue("Sample", "JAZZSOUNDS_PFOE", sJAZZSOUNDS_PFOE);
		engine->RegisterEnumValue("Sample", "LABRAT_BITE", sLABRAT_BITE);
		engine->RegisterEnumValue("Sample", "LABRAT_EYE2", sLABRAT_EYE2);
		engine->RegisterEnumValue("Sample", "LABRAT_EYE3", sLABRAT_EYE3);
		engine->RegisterEnumValue("Sample", "LABRAT_MOUSE1", sLABRAT_MOUSE1);
		engine->RegisterEnumValue("Sample", "LABRAT_MOUSE2", sLABRAT_MOUSE2);
		engine->RegisterEnumValue("Sample", "LABRAT_MOUSE3", sLABRAT_MOUSE3);
		engine->RegisterEnumValue("Sample", "LIZARD_LIZ1", sLIZARD_LIZ1);
		engine->RegisterEnumValue("Sample", "LIZARD_LIZ2", sLIZARD_LIZ2);
		engine->RegisterEnumValue("Sample", "LIZARD_LIZ4", sLIZARD_LIZ4);
		engine->RegisterEnumValue("Sample", "LIZARD_LIZ6", sLIZARD_LIZ6);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_DIE1", sLORISOUNDS_DIE1);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_HURT0", sLORISOUNDS_HURT0);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_HURT1", sLORISOUNDS_HURT1);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_HURT2", sLORISOUNDS_HURT2);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_HURT3", sLORISOUNDS_HURT3);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_HURT4", sLORISOUNDS_HURT4);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_HURT5", sLORISOUNDS_HURT5);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_HURT6", sLORISOUNDS_HURT6);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_HURT7", sLORISOUNDS_HURT7);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_LORI1", sLORISOUNDS_LORI1);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_LORI2", sLORISOUNDS_LORI2);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_LORIBOOM", sLORISOUNDS_LORIBOOM);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_LORIFALL", sLORISOUNDS_LORIFALL);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_LORIJUMP", sLORISOUNDS_LORIJUMP);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_LORIJUMP2", sLORISOUNDS_LORIJUMP2);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_LORIJUMP3", sLORISOUNDS_LORIJUMP3);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_LORIJUMP4", sLORISOUNDS_LORIJUMP4);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_TOUCH", sLORISOUNDS_TOUCH);
		engine->RegisterEnumValue("Sample", "LORISOUNDS_WEHOO", sLORISOUNDS_WEHOO);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_SELECT0", sMENUSOUNDS_SELECT0);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_SELECT1", sMENUSOUNDS_SELECT1);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_SELECT2", sMENUSOUNDS_SELECT2);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_SELECT3", sMENUSOUNDS_SELECT3);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_SELECT4", sMENUSOUNDS_SELECT4);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_SELECT5", sMENUSOUNDS_SELECT5);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_SELECT6", sMENUSOUNDS_SELECT6);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_TYPE", sMENUSOUNDS_TYPE);
		engine->RegisterEnumValue("Sample", "MENUSOUNDS_TYPEENTER", sMENUSOUNDS_TYPEENTER);
		engine->RegisterEnumValue("Sample", "MONKEY_SPLUT", sMONKEY_SPLUT);
		engine->RegisterEnumValue("Sample", "MONKEY_THROW", sMONKEY_THROW);
		engine->RegisterEnumValue("Sample", "MOTH_FLAPMOTH", sMOTH_FLAPMOTH);
		engine->RegisterEnumValue("Sample", "ORANGE_BOEML", sORANGE_BOEML);
		engine->RegisterEnumValue("Sample", "ORANGE_BOEMR", sORANGE_BOEMR);
		engine->RegisterEnumValue("Sample", "ORANGE_BUBBELSL", sORANGE_BUBBELSL);
		engine->RegisterEnumValue("Sample", "ORANGE_BUBBELSR", sORANGE_BUBBELSR);
		engine->RegisterEnumValue("Sample", "ORANGE_GLAS1L", sORANGE_GLAS1L);
		engine->RegisterEnumValue("Sample", "ORANGE_GLAS1R", sORANGE_GLAS1R);
		engine->RegisterEnumValue("Sample", "ORANGE_GLAS2L", sORANGE_GLAS2L);
		engine->RegisterEnumValue("Sample", "ORANGE_GLAS2R", sORANGE_GLAS2R);
		engine->RegisterEnumValue("Sample", "ORANGE_MERGE", sORANGE_MERGE);
		engine->RegisterEnumValue("Sample", "ORANGE_SWEEP0L", sORANGE_SWEEP0L);
		engine->RegisterEnumValue("Sample", "ORANGE_SWEEP0R", sORANGE_SWEEP0R);
		engine->RegisterEnumValue("Sample", "ORANGE_SWEEP1L", sORANGE_SWEEP1L);
		engine->RegisterEnumValue("Sample", "ORANGE_SWEEP1R", sORANGE_SWEEP1R);
		engine->RegisterEnumValue("Sample", "ORANGE_SWEEP2L", sORANGE_SWEEP2L);
		engine->RegisterEnumValue("Sample", "ORANGE_SWEEP2R", sORANGE_SWEEP2R);
		engine->RegisterEnumValue("Sample", "P2_CRUNCH", sP2_CRUNCH);
		engine->RegisterEnumValue("Sample", "P2_FART", sP2_FART);
		engine->RegisterEnumValue("Sample", "P2_FOEW1", sP2_FOEW1);
		engine->RegisterEnumValue("Sample", "P2_FOEW4", sP2_FOEW4);
		engine->RegisterEnumValue("Sample", "P2_FOEW5", sP2_FOEW5);
		engine->RegisterEnumValue("Sample", "P2_FROG1", sP2_FROG1);
		engine->RegisterEnumValue("Sample", "P2_FROG2", sP2_FROG2);
		engine->RegisterEnumValue("Sample", "P2_FROG3", sP2_FROG3);
		engine->RegisterEnumValue("Sample", "P2_FROG4", sP2_FROG4);
		engine->RegisterEnumValue("Sample", "P2_FROG5", sP2_FROG5);
		engine->RegisterEnumValue("Sample", "P2_KISS4", sP2_KISS4);
		engine->RegisterEnumValue("Sample", "P2_OPEN", sP2_OPEN);
		engine->RegisterEnumValue("Sample", "P2_PINCH1", sP2_PINCH1);
		engine->RegisterEnumValue("Sample", "P2_PINCH2", sP2_PINCH2);
		engine->RegisterEnumValue("Sample", "P2_PLOPSEQ1", sP2_PLOPSEQ1);
		engine->RegisterEnumValue("Sample", "P2_PLOPSEQ2", sP2_PLOPSEQ2);
		engine->RegisterEnumValue("Sample", "P2_PLOPSEQ3", sP2_PLOPSEQ3);
		engine->RegisterEnumValue("Sample", "P2_PLOPSEQ4", sP2_PLOPSEQ4);
		engine->RegisterEnumValue("Sample", "P2_POEP", sP2_POEP);
		engine->RegisterEnumValue("Sample", "P2_PTOEI", sP2_PTOEI);
		engine->RegisterEnumValue("Sample", "P2_SPLOUT", sP2_SPLOUT);
		engine->RegisterEnumValue("Sample", "P2_SPLUT", sP2_SPLUT);
		engine->RegisterEnumValue("Sample", "P2_THROW", sP2_THROW);
		engine->RegisterEnumValue("Sample", "P2_TONG", sP2_TONG);
		engine->RegisterEnumValue("Sample", "PICKUPS_BOING_CHECK", sPICKUPS_BOING_CHECK);
		engine->RegisterEnumValue("Sample", "PICKUPS_HELI2", sPICKUPS_HELI2);
		engine->RegisterEnumValue("Sample", "PICKUPS_STRETCH1A", sPICKUPS_STRETCH1A);
		engine->RegisterEnumValue("Sample", "PINBALL_BELL", sPINBALL_BELL);
		engine->RegisterEnumValue("Sample", "PINBALL_FLIP1", sPINBALL_FLIP1);
		engine->RegisterEnumValue("Sample", "PINBALL_FLIP2", sPINBALL_FLIP2);
		engine->RegisterEnumValue("Sample", "PINBALL_FLIP3", sPINBALL_FLIP3);
		engine->RegisterEnumValue("Sample", "PINBALL_FLIP4", sPINBALL_FLIP4);
		engine->RegisterEnumValue("Sample", "QUEEN_LADYUP", sQUEEN_LADYUP);
		engine->RegisterEnumValue("Sample", "QUEEN_SCREAM", sQUEEN_SCREAM);
		engine->RegisterEnumValue("Sample", "RAPIER_GOSTDIE", sRAPIER_GOSTDIE);
		engine->RegisterEnumValue("Sample", "RAPIER_GOSTLOOP", sRAPIER_GOSTLOOP);
		engine->RegisterEnumValue("Sample", "RAPIER_GOSTOOOH", sRAPIER_GOSTOOOH);
		engine->RegisterEnumValue("Sample", "RAPIER_GOSTRIP", sRAPIER_GOSTRIP);
		engine->RegisterEnumValue("Sample", "RAPIER_HITCHAR", sRAPIER_HITCHAR);
		engine->RegisterEnumValue("Sample", "ROBOT_BIG1", sROBOT_BIG1);
		engine->RegisterEnumValue("Sample", "ROBOT_BIG2", sROBOT_BIG2);
		engine->RegisterEnumValue("Sample", "ROBOT_CAN1", sROBOT_CAN1);
		engine->RegisterEnumValue("Sample", "ROBOT_CAN2", sROBOT_CAN2);
		engine->RegisterEnumValue("Sample", "ROBOT_HYDRO", sROBOT_HYDRO);
		engine->RegisterEnumValue("Sample", "ROBOT_HYDRO2", sROBOT_HYDRO2);
		engine->RegisterEnumValue("Sample", "ROBOT_HYDROFIL", sROBOT_HYDROFIL);
		engine->RegisterEnumValue("Sample", "ROBOT_HYDROPUF", sROBOT_HYDROPUF);
		engine->RegisterEnumValue("Sample", "ROBOT_IDLE1", sROBOT_IDLE1);
		engine->RegisterEnumValue("Sample", "ROBOT_IDLE2", sROBOT_IDLE2);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN1", sROBOT_JMPCAN1);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN10", sROBOT_JMPCAN10);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN2", sROBOT_JMPCAN2);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN3", sROBOT_JMPCAN3);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN4", sROBOT_JMPCAN4);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN5", sROBOT_JMPCAN5);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN6", sROBOT_JMPCAN6);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN7", sROBOT_JMPCAN7);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN8", sROBOT_JMPCAN8);
		engine->RegisterEnumValue("Sample", "ROBOT_JMPCAN9", sROBOT_JMPCAN9);
		engine->RegisterEnumValue("Sample", "ROBOT_METAL1", sROBOT_METAL1);
		engine->RegisterEnumValue("Sample", "ROBOT_METAL2", sROBOT_METAL2);
		engine->RegisterEnumValue("Sample", "ROBOT_METAL3", sROBOT_METAL3);
		engine->RegisterEnumValue("Sample", "ROBOT_METAL4", sROBOT_METAL4);
		engine->RegisterEnumValue("Sample", "ROBOT_METAL5", sROBOT_METAL5);
		engine->RegisterEnumValue("Sample", "ROBOT_OPEN", sROBOT_OPEN);
		engine->RegisterEnumValue("Sample", "ROBOT_OUT", sROBOT_OUT);
		engine->RegisterEnumValue("Sample", "ROBOT_POEP", sROBOT_POEP);
		engine->RegisterEnumValue("Sample", "ROBOT_POLE", sROBOT_POLE);
		engine->RegisterEnumValue("Sample", "ROBOT_SHOOT", sROBOT_SHOOT);
		engine->RegisterEnumValue("Sample", "ROBOT_STEP1", sROBOT_STEP1);
		engine->RegisterEnumValue("Sample", "ROBOT_STEP2", sROBOT_STEP2);
		engine->RegisterEnumValue("Sample", "ROBOT_STEP3", sROBOT_STEP3);
		engine->RegisterEnumValue("Sample", "ROCK_ROCK1", sROCK_ROCK1);
		engine->RegisterEnumValue("Sample", "RUSH_RUSH", sRUSH_RUSH);
		engine->RegisterEnumValue("Sample", "SCIENCE_PLOPKAOS", sSCIENCE_PLOPKAOS);
		engine->RegisterEnumValue("Sample", "SKELETON_BONE1", sSKELETON_BONE1);
		engine->RegisterEnumValue("Sample", "SKELETON_BONE2", sSKELETON_BONE2);
		engine->RegisterEnumValue("Sample", "SKELETON_BONE3", sSKELETON_BONE3);
		engine->RegisterEnumValue("Sample", "SKELETON_BONE5", sSKELETON_BONE5);
		engine->RegisterEnumValue("Sample", "SKELETON_BONE6", sSKELETON_BONE6);
		engine->RegisterEnumValue("Sample", "SKELETON_BONE7", sSKELETON_BONE7);
		engine->RegisterEnumValue("Sample", "SMALTREE_FALL", sSMALTREE_FALL);
		engine->RegisterEnumValue("Sample", "SMALTREE_GROUND", sSMALTREE_GROUND);
		engine->RegisterEnumValue("Sample", "SMALTREE_HEAD", sSMALTREE_HEAD);
		engine->RegisterEnumValue("Sample", "SONCSHIP_METAL1", sSONCSHIP_METAL1);
		engine->RegisterEnumValue("Sample", "SONCSHIP_MISSILE2", sSONCSHIP_MISSILE2);
		engine->RegisterEnumValue("Sample", "SONCSHIP_SCRAPE", sSONCSHIP_SCRAPE);
		engine->RegisterEnumValue("Sample", "SONCSHIP_SHIPLOOP", sSONCSHIP_SHIPLOOP);
		engine->RegisterEnumValue("Sample", "SONCSHIP_TARGETLOCK", sSONCSHIP_TARGETLOCK);
		engine->RegisterEnumValue("Sample", "SONICSHIP_METAL1", sSONCSHIP_METAL1); // Private/deprecated
		engine->RegisterEnumValue("Sample", "SONICSHIP_MISSILE2", sSONCSHIP_MISSILE2); // Private/deprecated
		engine->RegisterEnumValue("Sample", "SONICSHIP_SCRAPE", sSONCSHIP_SCRAPE); // Private/deprecated
		engine->RegisterEnumValue("Sample", "SONICSHIP_SHIPLOOP", sSONCSHIP_SHIPLOOP); // Private/deprecated
		engine->RegisterEnumValue("Sample", "SONICSHIP_TARGETLOCK", sSONCSHIP_TARGETLOCK); // Private/deprecated
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_AUTSCH1", sSPAZSOUNDS_AUTSCH1);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_AUTSCH2", sSPAZSOUNDS_AUTSCH2);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_BIRDSIT", sSPAZSOUNDS_BIRDSIT);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_BURP", sSPAZSOUNDS_BURP);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_CHIRP", sSPAZSOUNDS_CHIRP);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_EATBIRD", sSPAZSOUNDS_EATBIRD);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_HAHAHA", sSPAZSOUNDS_HAHAHA);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_HAHAHA2", sSPAZSOUNDS_HAHAHA2);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_HAPPY", sSPAZSOUNDS_HAPPY);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_HIHI", sSPAZSOUNDS_HIHI);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_HOHOHO1", sSPAZSOUNDS_HOHOHO1);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_HOOO", sSPAZSOUNDS_HOOO);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_KARATE7", sSPAZSOUNDS_KARATE7);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_KARATE8", sSPAZSOUNDS_KARATE8);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_OHOH", sSPAZSOUNDS_OHOH);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_OOOH", sSPAZSOUNDS_OOOH);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_WOOHOO", sSPAZSOUNDS_WOOHOO);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_YAHOO", sSPAZSOUNDS_YAHOO);
		engine->RegisterEnumValue("Sample", "SPAZSOUNDS_YAHOO2", sSPAZSOUNDS_YAHOO2);
		engine->RegisterEnumValue("Sample", "SPRING_BOING_DOWN", sSPRING_BOING_DOWN);
		engine->RegisterEnumValue("Sample", "SPRING_SPRING1", sSPRING_SPRING1);
		engine->RegisterEnumValue("Sample", "STEAM_STEAM", sSTEAM_STEAM);
		engine->RegisterEnumValue("Sample", "STONED_STONED", sSTONED_STONED);
		engine->RegisterEnumValue("Sample", "SUCKER_FART", sSUCKER_FART);
		engine->RegisterEnumValue("Sample", "SUCKER_PINCH1", sSUCKER_PINCH1);
		engine->RegisterEnumValue("Sample", "SUCKER_PINCH2", sSUCKER_PINCH2);
		engine->RegisterEnumValue("Sample", "SUCKER_PINCH3", sSUCKER_PINCH3);
		engine->RegisterEnumValue("Sample", "SUCKER_PLOPSEQ1", sSUCKER_PLOPSEQ1);
		engine->RegisterEnumValue("Sample", "SUCKER_PLOPSEQ2", sSUCKER_PLOPSEQ2);
		engine->RegisterEnumValue("Sample", "SUCKER_PLOPSEQ3", sSUCKER_PLOPSEQ3);
		engine->RegisterEnumValue("Sample", "SUCKER_PLOPSEQ4", sSUCKER_PLOPSEQ4);
		engine->RegisterEnumValue("Sample", "SUCKER_UP", sSUCKER_UP);
		engine->RegisterEnumValue("Sample", "TUFBOSS_CATCH", sTUFBOSS_CATCH);
		engine->RegisterEnumValue("Sample", "TUFBOSS_RELEASE", sTUFBOSS_RELEASE);
		engine->RegisterEnumValue("Sample", "TUFBOSS_SWING", sTUFBOSS_SWING);
		engine->RegisterEnumValue("Sample", "TURTLE_BITE3", sTURTLE_BITE3);
		engine->RegisterEnumValue("Sample", "TURTLE_HIDE", sTURTLE_HIDE);
		engine->RegisterEnumValue("Sample", "TURTLE_HITSHELL", sTURTLE_HITSHELL);
		engine->RegisterEnumValue("Sample", "TURTLE_IDLE1", sTURTLE_IDLE1);
		engine->RegisterEnumValue("Sample", "TURTLE_IDLE2", sTURTLE_IDLE2);
		engine->RegisterEnumValue("Sample", "TURTLE_NECK", sTURTLE_NECK);
		engine->RegisterEnumValue("Sample", "TURTLE_SPK1TURT", sTURTLE_SPK1TURT);
		engine->RegisterEnumValue("Sample", "TURTLE_SPK2TURT", sTURTLE_SPK2TURT);
		engine->RegisterEnumValue("Sample", "TURTLE_SPK3TURT", sTURTLE_SPK3TURT);
		engine->RegisterEnumValue("Sample", "TURTLE_SPK4TURT", sTURTLE_SPK4TURT);
		engine->RegisterEnumValue("Sample", "TURTLE_TURN", sTURTLE_TURN);
		engine->RegisterEnumValue("Sample", "UTERUS_CRABCLOSE", sUTERUS_CRABCLOSE);
		engine->RegisterEnumValue("Sample", "UTERUS_CRABOPEN2", sUTERUS_CRABOPEN2);
		engine->RegisterEnumValue("Sample", "UTERUS_SCISSORS1", sUTERUS_SCISSORS1);
		engine->RegisterEnumValue("Sample", "UTERUS_SCISSORS2", sUTERUS_SCISSORS2);
		engine->RegisterEnumValue("Sample", "UTERUS_SCISSORS3", sUTERUS_SCISSORS3);
		engine->RegisterEnumValue("Sample", "UTERUS_SCISSORS4", sUTERUS_SCISSORS4);
		engine->RegisterEnumValue("Sample", "UTERUS_SCISSORS5", sUTERUS_SCISSORS5);
		engine->RegisterEnumValue("Sample", "UTERUS_SCISSORS6", sUTERUS_SCISSORS6);
		engine->RegisterEnumValue("Sample", "UTERUS_SCISSORS7", sUTERUS_SCISSORS7);
		engine->RegisterEnumValue("Sample", "UTERUS_SCISSORS8", sUTERUS_SCISSORS8);
		engine->RegisterEnumValue("Sample", "UTERUS_SCREAM1", sUTERUS_SCREAM1);
		engine->RegisterEnumValue("Sample", "UTERUS_STEP1", sUTERUS_STEP1);
		engine->RegisterEnumValue("Sample", "UTERUS_STEP2", sUTERUS_STEP2);
		engine->RegisterEnumValue("Sample", "WIND_WIND2A", sWIND_WIND2A);
		engine->RegisterEnumValue("Sample", "WITCH_LAUGH", sWITCH_LAUGH);
		engine->RegisterEnumValue("Sample", "WITCH_MAGIC", sWITCH_MAGIC);
		engine->RegisterEnumValue("Sample", "XBILSY_BILLAPPEAR", sXBILSY_BILLAPPEAR);
		engine->RegisterEnumValue("Sample", "XBILSY_FINGERSNAP", sXBILSY_FINGERSNAP);
		engine->RegisterEnumValue("Sample", "XBILSY_FIRE", sXBILSY_FIRE);
		engine->RegisterEnumValue("Sample", "XBILSY_FIRESTART", sXBILSY_FIRESTART);
		engine->RegisterEnumValue("Sample", "XBILSY_SCARY3", sXBILSY_SCARY3);
		engine->RegisterEnumValue("Sample", "XBILSY_THUNDER", sXBILSY_THUNDER);
		engine->RegisterEnumValue("Sample", "XBILSY_ZIP", sXBILSY_ZIP);
		engine->RegisterEnumValue("Sample", "XLIZARD_LIZ1", sXLIZARD_LIZ1);
		engine->RegisterEnumValue("Sample", "XLIZARD_LIZ2", sXLIZARD_LIZ2);
		engine->RegisterEnumValue("Sample", "XLIZARD_LIZ4", sXLIZARD_LIZ4);
		engine->RegisterEnumValue("Sample", "XLIZARD_LIZ6", sXLIZARD_LIZ6);
		engine->RegisterEnumValue("Sample", "XTURTLE_BITE3", sXTURTLE_BITE3);
		engine->RegisterEnumValue("Sample", "XTURTLE_HIDE", sXTURTLE_HIDE);
		engine->RegisterEnumValue("Sample", "XTURTLE_HITSHELL", sXTURTLE_HITSHELL);
		engine->RegisterEnumValue("Sample", "XTURTLE_IDLE1", sXTURTLE_IDLE1);
		engine->RegisterEnumValue("Sample", "XTURTLE_IDLE2", sXTURTLE_IDLE2);
		engine->RegisterEnumValue("Sample", "XTURTLE_NECK", sXTURTLE_NECK);
		engine->RegisterEnumValue("Sample", "XTURTLE_SPK1TURT", sXTURTLE_SPK1TURT);
		engine->RegisterEnumValue("Sample", "XTURTLE_SPK2TURT", sXTURTLE_SPK2TURT);
		engine->RegisterEnumValue("Sample", "XTURTLE_SPK3TURT", sXTURTLE_SPK3TURT);
		engine->RegisterEnumValue("Sample", "XTURTLE_SPK4TURT", sXTURTLE_SPK4TURT);
		engine->RegisterEnumValue("Sample", "XTURTLE_TURN", sXTURTLE_TURN);
		engine->RegisterEnumValue("Sample", "ZDOG_AGRESSIV", sZDOG_AGRESSIV);
		engine->RegisterEnumValue("Sample", "ZDOG_SNIF1", sZDOG_SNIF1);
		engine->RegisterEnumValue("Sample", "ZDOG_WAF1", sZDOG_WAF1);
		engine->RegisterEnumValue("Sample", "ZDOG_WAF2", sZDOG_WAF2);
		engine->RegisterEnumValue("Sample", "ZDOG_WAF3", sZDOG_WAF3);

		engine->SetDefaultNamespace("AREA");
		engine->RegisterEnumValue("Area", "ONEWAY", areaONEWAY);
		engine->RegisterEnumValue("Area", "HURT", areaHURT);
		engine->RegisterEnumValue("Area", "VINE", areaVINE);
		engine->RegisterEnumValue("Area", "HOOK", areaHOOK);
		engine->RegisterEnumValue("Area", "SLIDE", areaSLIDE);
		engine->RegisterEnumValue("Area", "HPOLE", areaHPOLE);
		engine->RegisterEnumValue("Area", "VPOLE", areaVPOLE);
		engine->RegisterEnumValue("Area", "FLYOFF", areaFLYOFF);
		engine->RegisterEnumValue("Area", "RICOCHET", areaRICOCHET);
		engine->RegisterEnumValue("Area", "BELTRIGHT", areaBELTRIGHT);
		engine->RegisterEnumValue("Area", "BELTLEFT", areaBELTLEFT);
		engine->RegisterEnumValue("Area", "ACCBELTRIGHT", areaBELTACCRIGHT);
		engine->RegisterEnumValue("Area", "ACCBELTLEFT", areaBELTACCLEFT);
		engine->RegisterEnumValue("Area", "STOPENEMY", areaSTOPENEMY);
		engine->RegisterEnumValue("Area", "WINDLEFT", areaWINDLEFT);
		engine->RegisterEnumValue("Area", "WINDRIGHT", areaWINDRIGHT);
		engine->RegisterEnumValue("Area", "EOL", areaEOL);
		engine->RegisterEnumValue("Area", "WARPEOL", areaWARPEOL);
		engine->RegisterEnumValue("Area", "REVERTMORPH", areaENDMORPH);
		engine->RegisterEnumValue("Area", "FLOATUP", areaFLOATUP);
		engine->RegisterEnumValue("Area", "TRIGGERROCK", areaROCKTRIGGER);
		engine->RegisterEnumValue("Area", "DIMLIGHT", areaDIMLIGHT);
		engine->RegisterEnumValue("Area", "SETLIGHT", areaSETLIGHT);
		engine->RegisterEnumValue("Area", "LIMITXSCROLL", areaLIMITXSCROLL);
		engine->RegisterEnumValue("Area", "RESETLIGHT", areaRESETLIGHT);
		engine->RegisterEnumValue("Area", "WARPSECRET", areaWARPSECRET);
		engine->RegisterEnumValue("Area", "ECHO", areaECHO);
		engine->RegisterEnumValue("Area", "ACTIVATEBOSS", areaBOSSTRIGGER);
		engine->RegisterEnumValue("Area", "JAZZLEVELSTART", areaJAZZLEVELSTART);
		engine->RegisterEnumValue("Area", "JAZZSTART", areaJAZZLEVELSTART); // Private/deprecated
		engine->RegisterEnumValue("Area", "SPAZLEVELSTART", areaSPAZLEVELSTART);
		engine->RegisterEnumValue("Area", "SPAZSTART", areaSPAZLEVELSTART); // Private/deprecated
		engine->RegisterEnumValue("Area", "MPLEVELSTART", areaMPLEVELSTART);
		engine->RegisterEnumValue("Area", "MPSTART", areaMPLEVELSTART); // Private/deprecated
		engine->RegisterEnumValue("Area", "LORILEVELSTART", areaLORILEVELSTART);
		engine->RegisterEnumValue("Area", "LORISTART", areaLORILEVELSTART); // Private/deprecated
		engine->RegisterEnumValue("Area", "WARP", areaWARP);
		engine->RegisterEnumValue("Area", "WARPTARGET", areaWARPTARGET);
		engine->RegisterEnumValue("Area", "PATH", areaAREAID);
		engine->RegisterEnumValue("Area", "AREAID", areaAREAID); // Private/deprecated
		engine->RegisterEnumValue("Area", "NOFIREZONE", areaNOFIREZONE);
		engine->RegisterEnumValue("Area", "TRIGGERZONE", areaTRIGGERZONE);

		engine->RegisterEnumValue("Area", "SUCKERTUBE", aSUCKERTUBE);
		engine->RegisterEnumValue("Area", "TEXT", aTEXT);
		engine->RegisterEnumValue("Area", "WATERLEVEL", aWATERLEVEL);
		engine->RegisterEnumValue("Area", "MORPHFROG", aMORPHFROG);
		engine->RegisterEnumValue("Area", "WATERBLOCK", aWATERBLOCK);

		engine->SetDefaultNamespace("OBJECT");
		engine->RegisterEnumValue("Object", "BLASTERBULLET", aPLAYERBULLET1);
		engine->RegisterEnumValue("Object", "BOUNCERBULLET", aPLAYERBULLET2);
		engine->RegisterEnumValue("Object", "ICEBULLET", aPLAYERBULLET3);
		engine->RegisterEnumValue("Object", "SEEKERBULLET", aPLAYERBULLET4);
		engine->RegisterEnumValue("Object", "RFBULLET", aPLAYERBULLET5);
		engine->RegisterEnumValue("Object", "TOASTERBULLET", aPLAYERBULLET6);
		engine->RegisterEnumValue("Object", "FIREBALLBULLET", aPLAYERBULLET8);
		engine->RegisterEnumValue("Object", "ELECTROBULLET", aPLAYERBULLET9);
		engine->RegisterEnumValue("Object", "BLASTERBULLETPU", aPLAYERBULLETP1);
		engine->RegisterEnumValue("Object", "BOUNCERBULLETPU", aPLAYERBULLETP2);
		engine->RegisterEnumValue("Object", "ICEBULLETPU", aPLAYERBULLETP3);
		engine->RegisterEnumValue("Object", "SEEKERBULLETPU", aPLAYERBULLETP4);
		engine->RegisterEnumValue("Object", "RFBULLETPU", aPLAYERBULLETP5);
		engine->RegisterEnumValue("Object", "TOASTERBULLETPU", aPLAYERBULLETP6);
		engine->RegisterEnumValue("Object", "FIREBALLBULLETPU", aPLAYERBULLETP8);
		engine->RegisterEnumValue("Object", "ELECTROBULLETPU", aPLAYERBULLETP9);
		engine->RegisterEnumValue("Object", "FIRESHIELDBULLET", aPLAYERBULLETC1);
		engine->RegisterEnumValue("Object", "WATERSHIELDBULLET", aPLAYERBULLETC2);
		engine->RegisterEnumValue("Object", "BUBBLESHIELDBULLET", aPLAYERBULLETC2); // Private/deprecated
		engine->RegisterEnumValue("Object", "LIGHTNINGSHIELDBULLET", aPLAYERBULLETC3);
		engine->RegisterEnumValue("Object", "PLASMASHIELDBULLET", aPLAYERBULLETC3); // Private/deprecated
		engine->RegisterEnumValue("Object", "BULLET", aBULLET);
		engine->RegisterEnumValue("Object", "SMOKERING", aCATSMOKE);
		engine->RegisterEnumValue("Object", "SHARD", aSHARD);
		engine->RegisterEnumValue("Object", "EXPLOSION", aEXPLOSION);
		engine->RegisterEnumValue("Object", "BOUNCEONCE", aBOUNCEONCE);
		engine->RegisterEnumValue("Object", "FLICKERGEM", aREDGEMTEMP);
		engine->RegisterEnumValue("Object", "LASER", aPLAYERLASER);
		engine->RegisterEnumValue("Object", "UTERUSSPIKEBALL", aUTERUSEL);
		engine->RegisterEnumValue("Object", "BIRD", aBIRD);
		engine->RegisterEnumValue("Object", "BUBBLE", aBUBBLE);
		engine->RegisterEnumValue("Object", "ICEAMMO3", aGUN3AMMO3);
		engine->RegisterEnumValue("Object", "BOUNCERAMMO3", aGUN2AMMO3);
		engine->RegisterEnumValue("Object", "SEEKERAMMO3", aGUN4AMMO3);
		engine->RegisterEnumValue("Object", "RFAMMO3", aGUN5AMMO3);
		engine->RegisterEnumValue("Object", "TOASTERAMMO3", aGUN6AMMO3);
		engine->RegisterEnumValue("Object", "TNTAMMO3", aGUN7AMMO3);
		engine->RegisterEnumValue("Object", "GUN8AMMO3", aGUN8AMMO3);
		engine->RegisterEnumValue("Object", "GUN9AMMO3", aGUN9AMMO3);
		engine->RegisterEnumValue("Object", "TURTLESHELL", aTURTLESHELL);
		engine->RegisterEnumValue("Object", "SWINGINGVINE", aSWINGVINE);
		engine->RegisterEnumValue("Object", "BOMB", aBOMB);
		engine->RegisterEnumValue("Object", "SILVERCOIN", aSILVERCOIN);
		engine->RegisterEnumValue("Object", "GOLDCOIN", aGOLDCOIN);
		engine->RegisterEnumValue("Object", "GUNCRATE", aGUNCRATE);
		engine->RegisterEnumValue("Object", "CARROTCRATE", aCARROTCRATE);
		engine->RegisterEnumValue("Object", "ONEUPCRATE", a1UPCRATE);
		engine->RegisterEnumValue("Object", "GEMBARREL", aGEMBARREL);
		engine->RegisterEnumValue("Object", "CARROTBARREL", aCARROTBARREL);
		engine->RegisterEnumValue("Object", "ONEUPBARREL", a1UPBARREL);
		engine->RegisterEnumValue("Object", "BOMBCRATE", aBOMBCRATE);
		engine->RegisterEnumValue("Object", "ICEAMMO15", aGUN3AMMO15);
		engine->RegisterEnumValue("Object", "BOUNCERAMMO15", aGUN2AMMO15);
		engine->RegisterEnumValue("Object", "SEEKERAMMO15", aGUN4AMMO15);
		engine->RegisterEnumValue("Object", "RFAMMO15", aGUN5AMMO15);
		engine->RegisterEnumValue("Object", "TOASTERAMMO15", aGUN6AMMO15);
		engine->RegisterEnumValue("Object", "TNT", aTNT);
		engine->RegisterEnumValue("Object", "AIRBOARDGENERATOR", aAIRBOARDGENERATOR);
		engine->RegisterEnumValue("Object", "FROZENSPRING", aFROZENGREENSPRING);
		engine->RegisterEnumValue("Object", "FASTFIRE", aGUNFASTFIRE);
		engine->RegisterEnumValue("Object", "SPRINGCRATE", aSPRINGCRATE);
		engine->RegisterEnumValue("Object", "REDGEM", aREDGEM);
		engine->RegisterEnumValue("Object", "GREENGEM", aGREENGEM);
		engine->RegisterEnumValue("Object", "BLUEGEM", aBLUEGEM);
		engine->RegisterEnumValue("Object", "PURPLEGEM", aPURPLEGEM);
		engine->RegisterEnumValue("Object", "SUPERGEM", aSUPERREDGEM);
		engine->RegisterEnumValue("Object", "BIRDCAGE", aBIRDCAGE);
		engine->RegisterEnumValue("Object", "GUNBARREL", aGUNBARREL);
		engine->RegisterEnumValue("Object", "GEMCRATE", aGEMCRATE);
		engine->RegisterEnumValue("Object", "MORPH", aMORPHMONITOR);
		engine->RegisterEnumValue("Object", "CARROT", aENERGYUP);
		engine->RegisterEnumValue("Object", "FULLENERGY", aFULLENERGY);
		engine->RegisterEnumValue("Object", "FIRESHIELD", aFIRESHIELD);
		engine->RegisterEnumValue("Object", "WATERSHIELD", aWATERSHIELD);
		engine->RegisterEnumValue("Object", "BUBBLESHIELD", aWATERSHIELD); // Private/deprecated
		engine->RegisterEnumValue("Object", "LIGHTNINGSHIELD", aLIGHTSHIELD);
		engine->RegisterEnumValue("Object", "PLASMASHIELD", aLIGHTSHIELD); // Private/deprecated
		engine->RegisterEnumValue("Object", "FASTFEET", aFASTFEET);
		engine->RegisterEnumValue("Object", "ONEUP", aEXTRALIFE);
		engine->RegisterEnumValue("Object", "EXTRALIFE", aEXTRALIFE); // Private/deprecated
		engine->RegisterEnumValue("Object", "EXTRALIVE", aEXTRALIFE); // Private/deprecated
		engine->RegisterEnumValue("Object", "EOLPOST", aENDOFLEVELPOST);
		engine->RegisterEnumValue("Object", "SAVEPOST", aSAVEPOST);
		engine->RegisterEnumValue("Object", "CHECKPOINT", aSAVEPOST); // Private/deprecated
		engine->RegisterEnumValue("Object", "BONUSPOST", aBONUSLEVELPOST);
		engine->RegisterEnumValue("Object", "REDSPRING", aREDSPRING);
		engine->RegisterEnumValue("Object", "GREENSPRING", aGREENSPRING);
		engine->RegisterEnumValue("Object", "BLUESPRING", aBLUESPRING);
		engine->RegisterEnumValue("Object", "INVINCIBILITY", aINVINCIBILITY);
		engine->RegisterEnumValue("Object", "EXTRATIME", aEXTRATIME);
		engine->RegisterEnumValue("Object", "FREEZER", aFREEZER);
		engine->RegisterEnumValue("Object", "FREEZEENEMIES", aFREEZER); // Private/deprecated
		engine->RegisterEnumValue("Object", "HORREDSPRING", aHREDSPRING);
		engine->RegisterEnumValue("Object", "HORGREENSPRING", aHGREENSPRING);
		engine->RegisterEnumValue("Object", "HORBLUESPRING", aHBLUESPRING);
		engine->RegisterEnumValue("Object", "BIRDMORPH", aBIRDMORPHMONITOR);
		engine->RegisterEnumValue("Object", "TRIGGERCRATE", aTRIGGERCRATE);
		engine->RegisterEnumValue("Object", "FLYCARROT", aFLYCARROT);
		engine->RegisterEnumValue("Object", "RECTREDGEM", aRECTREDGEM);
		engine->RegisterEnumValue("Object", "RECTGREENGEM", aRECTGREENGEM);
		engine->RegisterEnumValue("Object", "RECTBLUEGEM", aRECTBLUEGEM);
		engine->RegisterEnumValue("Object", "TUFTURT", aTUFTURT);
		engine->RegisterEnumValue("Object", "TUFBOSS", aTUFBOSS);
		engine->RegisterEnumValue("Object", "LABRAT", aLABRAT);
		engine->RegisterEnumValue("Object", "DRAGON", aDRAGON);
		engine->RegisterEnumValue("Object", "LIZARD", aLIZARD);
		engine->RegisterEnumValue("Object", "BEE", aBUMBEE);
		engine->RegisterEnumValue("Object", "BUMBEE", aBUMBEE); // Private/deprecated
		engine->RegisterEnumValue("Object", "RAPIER", aRAPIER);
		engine->RegisterEnumValue("Object", "SPARK", aSPARK);
		engine->RegisterEnumValue("Object", "BAT", aBAT);
		engine->RegisterEnumValue("Object", "SUCKER", aSUCKER);
		engine->RegisterEnumValue("Object", "CATERPILLAR", aCATERPILLAR);
		engine->RegisterEnumValue("Object", "CHESHIRE1", aCHESHIRE1);
		engine->RegisterEnumValue("Object", "CHESHIRE2", aCHESHIRE2);
		engine->RegisterEnumValue("Object", "HATTER", aHATTER);
		engine->RegisterEnumValue("Object", "BILSY", aBILSYBOSS);
		engine->RegisterEnumValue("Object", "SKELETON", aSKELETON);
		engine->RegisterEnumValue("Object", "DOGGYDOGG", aDOGGYDOGG);
		engine->RegisterEnumValue("Object", "NORMTURTLE", aNORMTURTLE);
		engine->RegisterEnumValue("Object", "HELMUT", aHELMUT);
		engine->RegisterEnumValue("Object", "DEMON", aDEMON);
		engine->RegisterEnumValue("Object", "DRAGONFLY", aDRAGONFLY);
		engine->RegisterEnumValue("Object", "MONKEY", aMONKEY);
		engine->RegisterEnumValue("Object", "FATCHICK", aFATCHK);
		engine->RegisterEnumValue("Object", "FENCER", aFENCER);
		engine->RegisterEnumValue("Object", "FISH", aFISH);
		engine->RegisterEnumValue("Object", "MOTH", aMOTH);
		engine->RegisterEnumValue("Object", "STEAM", aSTEAM);
		engine->RegisterEnumValue("Object", "ROTATINGROCK", aROCK);
		engine->RegisterEnumValue("Object", "BLASTERPOWERUP", aGUN1POWER);
		engine->RegisterEnumValue("Object", "BOUNCERPOWERUP", aGUN2POWER);
		engine->RegisterEnumValue("Object", "ICEPOWERUP", aGUN3POWER);
		engine->RegisterEnumValue("Object", "SEEKERPOWERUP", aGUN4POWER);
		engine->RegisterEnumValue("Object", "RFPOWERUP", aGUN5POWER);
		engine->RegisterEnumValue("Object", "TOASTERPOWERUP", aGUN6POWER);
		engine->RegisterEnumValue("Object", "LEFTPADDLE", aPINLEFTPADDLE);
		engine->RegisterEnumValue("Object", "RIGHTPADDLE", aPINRIGHTPADDLE);
		engine->RegisterEnumValue("Object", "FIVEHUNDREDBUMP", aPIN500BUMP);
		engine->RegisterEnumValue("Object", "CARROTBUMP", aPINCARROTBUMP);
		engine->RegisterEnumValue("Object", "APPLE", aAPPLE);
		engine->RegisterEnumValue("Object", "BANANA", aBANANA);
		engine->RegisterEnumValue("Object", "CHERRY", aCHERRY);
		engine->RegisterEnumValue("Object", "ORANGE", aORANGE);
		engine->RegisterEnumValue("Object", "PEAR", aPEAR);
		engine->RegisterEnumValue("Object", "PRETZEL", aPRETZEL);
		engine->RegisterEnumValue("Object", "STRAWBERRY", aSTRAWBERRY);
		engine->RegisterEnumValue("Object", "STEADYLIGHT", aSTEADYLIGHT);
		engine->RegisterEnumValue("Object", "PULZELIGHT", aPULZELIGHT);
		engine->RegisterEnumValue("Object", "PULSELIGHT", aPULZELIGHT); // Private/deprecated
		engine->RegisterEnumValue("Object", "FLICKERLIGHT", aFLICKERLIGHT);
		engine->RegisterEnumValue("Object", "QUEEN", aQUEENBOSS);
		engine->RegisterEnumValue("Object", "FLOATSUCKER", aFLOATSUCKER);
		engine->RegisterEnumValue("Object", "BRIDGE", aBRIDGE);
		engine->RegisterEnumValue("Object", "LEMON", aLEMON);
		engine->RegisterEnumValue("Object", "LIME", aLIME);
		engine->RegisterEnumValue("Object", "THING", aTHING);
		engine->RegisterEnumValue("Object", "WATERMELON", aWMELON);
		engine->RegisterEnumValue("Object", "PEACH", aPEACH);
		engine->RegisterEnumValue("Object", "GRAPES", aGRAPES);
		engine->RegisterEnumValue("Object", "LETTUCE", aLETTUCE);
		engine->RegisterEnumValue("Object", "EGGPLANT", aEGGPLANT);
		engine->RegisterEnumValue("Object", "CUCUMB", aCUCUMB);
		engine->RegisterEnumValue("Object", "CUCUMBER", aCUCUMB); // Private/deprecated
		engine->RegisterEnumValue("Object", "COKE", aCOKE);
		engine->RegisterEnumValue("Object", "SOFTDRINK", aCOKE); // Private/deprecated
		engine->RegisterEnumValue("Object", "PEPSI", aPEPSI);
		engine->RegisterEnumValue("Object", "SODAPOP", aCOKE); // Private/deprecated
		engine->RegisterEnumValue("Object", "MILK", aMILK);
		engine->RegisterEnumValue("Object", "PIE", aPIE);
		engine->RegisterEnumValue("Object", "CAKE", aCAKE);
		engine->RegisterEnumValue("Object", "DONUT", aDONUT);
		engine->RegisterEnumValue("Object", "CUPCAKE", aCUPCAKE);
		engine->RegisterEnumValue("Object", "CHIPS", aCHIPS);
		engine->RegisterEnumValue("Object", "CANDY", aCANDY1);
		engine->RegisterEnumValue("Object", "CHOCBAR", aCHOCBAR);
		engine->RegisterEnumValue("Object", "aCHOCOLATEBAR", aCHOCBAR); // Private/deprecated
		engine->RegisterEnumValue("Object", "ICECREAM", aICECREAM);
		engine->RegisterEnumValue("Object", "BURGER", aBURGER);
		engine->RegisterEnumValue("Object", "PIZZA", aPIZZA);
		engine->RegisterEnumValue("Object", "FRIES", aFRIES);
		engine->RegisterEnumValue("Object", "CHICKENLEG", aCHICKLEG);
		engine->RegisterEnumValue("Object", "SANDWICH", aSANDWICH);
		engine->RegisterEnumValue("Object", "TACO", aTACOBELL);
		engine->RegisterEnumValue("Object", "WEENIE", aWEENIE);
		engine->RegisterEnumValue("Object", "HAM", aHAM);
		engine->RegisterEnumValue("Object", "CHEESE", aCHEESE);
		engine->RegisterEnumValue("Object", "FLOATLIZARD", aFLOATLIZARD);
		engine->RegisterEnumValue("Object", "STANDMONKEY", aSTANDMONKEY);
		engine->RegisterEnumValue("Object", "DESTRUCTSCENERY", aDESTRUCTSCENERY);
		engine->RegisterEnumValue("Object", "DESTRUCTSCENERYBOMB", aDESTRUCTSCENERYBOMB);
		engine->RegisterEnumValue("Object", "TNTDESTRUCTSCENERY", aDESTRUCTSCENERYBOMB); // Private/deprecated
		engine->RegisterEnumValue("Object", "COLLAPSESCENERY", aCOLLAPSESCENERY);
		engine->RegisterEnumValue("Object", "STOMPSCENERY", aSTOMPSCENERY);
		engine->RegisterEnumValue("Object", "GEMSTOMP", aGEMSTOMP);
		engine->RegisterEnumValue("Object", "RAVEN", aRAVEN);
		engine->RegisterEnumValue("Object", "TUBETURTLE", aTUBETURTLE);
		engine->RegisterEnumValue("Object", "GEMRING", aGEMRING);
		engine->RegisterEnumValue("Object", "SMALLTREE", aROTSMALLTREE);
		engine->RegisterEnumValue("Object", "AMBIENTSOUND", aAMBIENTSOUND);
		engine->RegisterEnumValue("Object", "UTERUS", aUTERUS);
		engine->RegisterEnumValue("Object", "CRAB", aCRAB);
		engine->RegisterEnumValue("Object", "WITCH", aWITCH);
		engine->RegisterEnumValue("Object", "ROCKETTURTLE", aROCKTURT);
		engine->RegisterEnumValue("Object", "BUBBA", aBUBBA);
		engine->RegisterEnumValue("Object", "DEVILDEVAN", aDEVILDEVAN);
		engine->RegisterEnumValue("Object", "DEVANROBOT", aDEVANROBOT);
		engine->RegisterEnumValue("Object", "ROBOT", aROBOT);
		engine->RegisterEnumValue("Object", "CARROTUSPOLE", aCARROTUSPOLE);
		engine->RegisterEnumValue("Object", "PSYCHPOLE", aPSYCHPOLE);
		engine->RegisterEnumValue("Object", "DIAMONDUSPOLE", aDIAMONDUSPOLE);
		engine->RegisterEnumValue("Object", "FRUITPLATFORM", aFRUITPLATFORM);
		engine->RegisterEnumValue("Object", "BOLLPLATFORM", aBOLLPLATFORM);
		engine->RegisterEnumValue("Object", "GRASSPLATFORM", aGRASSPLATFORM);
		engine->RegisterEnumValue("Object", "PINKPLATFORM", aPINKPLATFORM);
		engine->RegisterEnumValue("Object", "SONICPLATFORM", aSONICPLATFORM);
		engine->RegisterEnumValue("Object", "SPIKEPLATFORM", aSPIKEPLATFORM);
		engine->RegisterEnumValue("Object", "SPIKEBOLL", aSPIKEBOLL);
		engine->RegisterEnumValue("Object", "GENERATOR", aGENERATOR);
		engine->RegisterEnumValue("Object", "EVA", aEVA);
		engine->RegisterEnumValue("Object", "BUBBLER", aBUBBLER);
		engine->RegisterEnumValue("Object", "TNTPOWERUP", aTNTPOWER);
		engine->RegisterEnumValue("Object", "GUN8POWERUP", aGUN8POWER);
		engine->RegisterEnumValue("Object", "GUN9POWERUP", aGUN9POWER);
		engine->RegisterEnumValue("Object", "SPIKEBOLL3D", aSPIKEBOLL3D);
		engine->RegisterEnumValue("Object", "SPRINGCORD", aSPRINGCORD);
		engine->RegisterEnumValue("Object", "BEES", aBEES);
		engine->RegisterEnumValue("Object", "COPTER", aCOPTER);
		engine->RegisterEnumValue("Object", "LASERSHIELD", aLASERSHIELD);
		engine->RegisterEnumValue("Object", "STOPWATCH", aSTOPWATCH);
		engine->RegisterEnumValue("Object", "JUNGLEPOLE", aJUNGLEPOLE);
		engine->RegisterEnumValue("Object", "WARP", areaWARP);
		engine->RegisterEnumValue("Object", "BIGROCK", aBIGROCK);
		engine->RegisterEnumValue("Object", "BIGBOX", aBIGBOX);
		engine->RegisterEnumValue("Object", "TRIGGERSCENERY", aTRIGGERSCENERY);
		engine->RegisterEnumValue("Object", "BOLLY", aSONICBOSS);
		engine->RegisterEnumValue("Object", "BUTTERFLY", aBUTTERFLY);
		engine->RegisterEnumValue("Object", "BEEBOY", aBEEBOY);
		engine->RegisterEnumValue("Object", "SNOW", aSNOW);
		engine->RegisterEnumValue("Object", "TWEEDLEBOSS", aTWEEDLEBOSS);
		engine->RegisterEnumValue("Object", "AIRBOARD", aAIRBOARD);
		engine->RegisterEnumValue("Object", "CTFBASE", aFLAG);
		engine->RegisterEnumValue("Object", "XMASNORMTURTLE", aXNORMTURTLE);
		engine->RegisterEnumValue("Object", "XMASLIZARD", aXLIZARD);
		engine->RegisterEnumValue("Object", "XMASFLOATLIZARD", aXFLOATLIZARD);
		engine->RegisterEnumValue("Object", "XMASBILSY", aXBILSYBOSS);
		engine->RegisterEnumValue("Object", "CAT", aZCAT);
		engine->RegisterEnumValue("Object", "PACMANGHOST", aZGHOST);

		engine->SetDefaultNamespace("BEHAVIOR");
		engine->RegisterEnumValue("Behavior", "DEFAULT", -1);
		engine->RegisterEnumValue("Behavior", "INACTIVE", 0);
		engine->RegisterEnumValue("Behavior", "EXPLOSION2", 4199984);
		engine->RegisterEnumValue("Behavior", "PADDLE", 4201216);
		engine->RegisterEnumValue("Behavior", "BUMP", 4202160);
		engine->RegisterEnumValue("Behavior", "BUBBLE", 4202656);
		engine->RegisterEnumValue("Behavior", "ROTATINGROCK", 4203152);
		engine->RegisterEnumValue("Behavior", "STEAM", 4205584);
		engine->RegisterEnumValue("Behavior", "EXPLOSION", 4205904);
		engine->RegisterEnumValue("Behavior", "SHARD", 4206032);
		engine->RegisterEnumValue("Behavior", "BONE", 4206768);
		engine->RegisterEnumValue("Behavior", "BOUNCEONCE", 4207664);
		engine->RegisterEnumValue("Behavior", "AIRBOARDFALL", 4208448);
		engine->RegisterEnumValue("Behavior", "SMOKERING", 4208752);
		engine->RegisterEnumValue("Behavior", "PICKUP", 4209152);
		engine->RegisterEnumValue("Behavior", "AIRBOARD", 4210032);
		engine->RegisterEnumValue("Behavior", "FLICKERGEM", 4210304);
		engine->RegisterEnumValue("Behavior", "DIAMONDSAREFOREVER", 4210768);
		engine->RegisterEnumValue("Behavior", "WALKINGENEMY", 4210960);
		engine->RegisterEnumValue("Behavior", "SPRING", 4211776);
		engine->RegisterEnumValue("Behavior", "EOLPOST", 4213280);
		engine->RegisterEnumValue("Behavior", "CHECKPOINT", 4213552);
		engine->RegisterEnumValue("Behavior", "BONUSPOST", 4214240);
		engine->RegisterEnumValue("Behavior", "MONITOR", 4215440);
		engine->RegisterEnumValue("Behavior", "CRATE", 4215888);
		engine->RegisterEnumValue("Behavior", "SUPERGEM", 4218912);
		engine->RegisterEnumValue("Behavior", "AMMO15", 4220192);
		engine->RegisterEnumValue("Behavior", "BIGOBJECT", 4221088);
		engine->RegisterEnumValue("Behavior", "CHESHIRE1", 4221552);
		engine->RegisterEnumValue("Behavior", "CHESHIRE2", 4222272);
		engine->RegisterEnumValue("Behavior", "HATTER", 4223488);
		engine->RegisterEnumValue("Behavior", "CATERPILLAR", 4224816);
		engine->RegisterEnumValue("Behavior", "DOGGYDOGG", 4226208);
		engine->RegisterEnumValue("Behavior", "SKELETON", 4227696);
		engine->RegisterEnumValue("Behavior", "TURTLESHELL", 4228544);
		engine->RegisterEnumValue("Behavior", "NORMTURTLE", 4229648);
		engine->RegisterEnumValue("Behavior", "DRAGON", 4232640);
		engine->RegisterEnumValue("Behavior", "BAT", 4233808);
		engine->RegisterEnumValue("Behavior", "SWINGINGVINE", 4235072);
		engine->RegisterEnumValue("Behavior", "STEADYLIGHT", 4235424);
		engine->RegisterEnumValue("Behavior", "PULZELIGHT", 4235520);
		engine->RegisterEnumValue("Behavior", "PULSELIGHT", 4235520);
		engine->RegisterEnumValue("Behavior", "FLICKERLIGHT", 4235808);
		engine->RegisterEnumValue("Behavior", "LABRAT", 4236080);
		engine->RegisterEnumValue("Behavior", "SUCKER", 4238128);
		engine->RegisterEnumValue("Behavior", "FLOATSUCKER", 4239008);
		engine->RegisterEnumValue("Behavior", "SPARK", 4240288);
		engine->RegisterEnumValue("Behavior", "HELMUT", 4241184);
		engine->RegisterEnumValue("Behavior", "FATCHICK", 4242528);
		engine->RegisterEnumValue("Behavior", "FENCER", 4243776);
		engine->RegisterEnumValue("Behavior", "DEMON", 4244976);
		engine->RegisterEnumValue("Behavior", "MOTH", 4246208);
		engine->RegisterEnumValue("Behavior", "DRAGONFLY", 4247808);
		engine->RegisterEnumValue("Behavior", "BRIDGE", 4250016);
		engine->RegisterEnumValue("Behavior", "FLOATLIZARD", 4251552);
		engine->RegisterEnumValue("Behavior", "COPTER", 4254400);
		engine->RegisterEnumValue("Behavior", "MONKEY", 4255424);
		engine->RegisterEnumValue("Behavior", "DESTRUCTSCENERY", 4257296);
		engine->RegisterEnumValue("Behavior", "TRIGGERSCENERY", 4259264);
		engine->RegisterEnumValue("Behavior", "GEMSTOMP", 4260080);
		engine->RegisterEnumValue("Behavior", "RAVEN", 4260640);
		engine->RegisterEnumValue("Behavior", "GEMRING", 4262144);
		engine->RegisterEnumValue("Behavior", "POLE", 4263040);
		engine->RegisterEnumValue("Behavior", "AMBIENTSOUND", 4264528);
		engine->RegisterEnumValue("Behavior", "PLATFORM", 4265072);
		engine->RegisterEnumValue("Behavior", "GENERATOR", 4266896);
		engine->RegisterEnumValue("Behavior", "AIRBOARDGENERATOR", 4267456);
		engine->RegisterEnumValue("Behavior", "TUBETURTLE", 4267760);
		engine->RegisterEnumValue("Behavior", "EVA", 4268384);
		engine->RegisterEnumValue("Behavior", "BUBBLER", 4269456);
		engine->RegisterEnumValue("Behavior", "SPIKEBOLL3D", 4269920);
		engine->RegisterEnumValue("Behavior", "FISH", 4271344);
		engine->RegisterEnumValue("Behavior", "RAPIER", 4272416);
		engine->RegisterEnumValue("Behavior", "LASER", 4273632);
		engine->RegisterEnumValue("Behavior", "UFO", 4273680);
		engine->RegisterEnumValue("Behavior", "WARP", 4274528);
		engine->RegisterEnumValue("Behavior", "BEE", 4275584);
		engine->RegisterEnumValue("Behavior", "BUMBEE", 4275584);
		engine->RegisterEnumValue("Behavior", "WITCHBULLET", 4276880);
		engine->RegisterEnumValue("Behavior", "WITCH", 4277424);
		engine->RegisterEnumValue("Behavior", "BUTTERFLY", 4278624);
		engine->RegisterEnumValue("Behavior", "BEEBOY", 4278880);
		engine->RegisterEnumValue("Behavior", "SNOW", 4281168);
		engine->RegisterEnumValue("Behavior", "FLAG", 4281456);
		engine->RegisterEnumValue("Behavior", "BIRDFEATHER", 4282992);
		engine->RegisterEnumValue("Behavior", "BIRD", 4287264);
		engine->RegisterEnumValue("Behavior", "BIRDCAGE", 4287568);
		engine->RegisterEnumValue("Behavior", "BULLET", 4288304);
		engine->RegisterEnumValue("Behavior", "ICEBULLETPU", 4289712);
		engine->RegisterEnumValue("Behavior", "BOUNCERBULLET", 4291504);
		engine->RegisterEnumValue("Behavior", "BOUNCERBULLETPU", 4292320);
		engine->RegisterEnumValue("Behavior", "WATERSHIELDBULLET", 4293248);
		engine->RegisterEnumValue("Behavior", "BUBBLESHIELDBULLET", 4293248);
		engine->RegisterEnumValue("Behavior", "RFBULLET", 4293904);
		engine->RegisterEnumValue("Behavior", "BURNING", 4294208);
		engine->RegisterEnumValue("Behavior", "TOASTERBULLET", 4294992);
		engine->RegisterEnumValue("Behavior", "BOMB", 4295472);
		engine->RegisterEnumValue("Behavior", "MONKEYBULLET", 4296352);
		engine->RegisterEnumValue("Behavior", "TNT", 4296832);
		engine->RegisterEnumValue("Behavior", "SEEKERBULLET", 4297648);
		engine->RegisterEnumValue("Behavior", "PEPPERBULLET", 4299568);
		engine->RegisterEnumValue("Behavior", "ELECTROBULLET", 4299952);
		engine->RegisterEnumValue("Behavior", "CRAB", 4322144);
		engine->RegisterEnumValue("Behavior", "UTERUSSPIKEBALL", 4323120);
		engine->RegisterEnumValue("Behavior", "UTERUS", 4323728);
		engine->RegisterEnumValue("Behavior", "ROBOTSHARD", 4326144);
		engine->RegisterEnumValue("Behavior", "ROBOT", 4327024);
		engine->RegisterEnumValue("Behavior", "ROCKETTURTLE", 4332224);
		engine->RegisterEnumValue("Behavior", "TUFBOSSBULLET", 4333632);
		engine->RegisterEnumValue("Behavior", "TUFBOSS", 4334080);
		engine->RegisterEnumValue("Behavior", "TWEEDLE", 4335792);
		engine->RegisterEnumValue("Behavior", "QUEEN", 4335984);
		engine->RegisterEnumValue("Behavior", "BUBBA", 4338096);
		engine->RegisterEnumValue("Behavior", "DEVILDEVAN", 4340480);
		engine->RegisterEnumValue("Behavior", "BOLLYBULLET", 4345280);
		engine->RegisterEnumValue("Behavior", "BOLLYSPIKEBALL", 4345568);
		engine->RegisterEnumValue("Behavior", "BOLLYBOTTOM", 4345792);
		engine->RegisterEnumValue("Behavior", "BOLLYTOP", 4346352);
		engine->RegisterEnumValue("Behavior", "BILSYBULLET", 4349136);
		engine->RegisterEnumValue("Behavior", "BILSY", 4349920);
		engine->RegisterEnumValue("Behavior", "BEES", 4765824);
		engine->RegisterEnumValue("Behavior", "CORPSE", 270037360);
		engine->RegisterEnumValue("Behavior", "ROCKETTURTLEPLUS", 270037968);


		engine->SetDefaultNamespace("ANIM");
		engine->RegisterEnumValue("Set", "AMMO", mAMMO);
		engine->RegisterEnumValue("Set", "BAT", mBAT);
		engine->RegisterEnumValue("Set", "BEEBOY", mBEEBOY);
		engine->RegisterEnumValue("Set", "BEES", mBEES);
		engine->RegisterEnumValue("Set", "BIGBOX", mBIGBOX);
		engine->RegisterEnumValue("Set", "BIGROCK", mBIGROCK);
		engine->RegisterEnumValue("Set", "BIGTREE", mBIGTREE);
		engine->RegisterEnumValue("Set", "BILSBOSS", mBILSBOSS);
		engine->RegisterEnumValue("Set", "BIRD", mBIRD);
		engine->RegisterEnumValue("Set", "BIRD3D", mBIRD3D);
		engine->RegisterEnumValue("Set", "BOLLPLAT", mBOLLPLAT);
		engine->RegisterEnumValue("Set", "BONUS", mBONUS);
		engine->RegisterEnumValue("Set", "BOSS", mBOSS);
		engine->RegisterEnumValue("Set", "BRIDGE", mBRIDGE);
		engine->RegisterEnumValue("Set", "BUBBA", mBUBBA);
		engine->RegisterEnumValue("Set", "BUMBEE", mBUMBEE);
		engine->RegisterEnumValue("Set", "BUTTERFLY", mBUTTERFLY);
		engine->RegisterEnumValue("Set", "CARROTPOLE", mCARROTPOLE);
		engine->RegisterEnumValue("Set", "CAT", mCAT);
		engine->RegisterEnumValue("Set", "CAT2", mCAT2);
		engine->RegisterEnumValue("Set", "CATERPIL", mCATERPIL);
		engine->RegisterEnumValue("Set", "CHUCK", mCHUCK);
		engine->RegisterEnumValue("Set", "COMMON", mCOMMON);
		engine->RegisterEnumValue("Set", "CONTINUE", mCONTINUE);
		engine->RegisterEnumValue("Set", "DEMON", mDEMON);
		engine->RegisterEnumValue("Set", "DESTSCEN", mDESTSCEN);
		engine->RegisterEnumValue("Set", "DEVAN", mDEVAN);
		engine->RegisterEnumValue("Set", "DEVILDEVAN", mDEVILDEVAN);
		engine->RegisterEnumValue("Set", "DIAMPOLE", mDIAMPOLE);
		engine->RegisterEnumValue("Set", "DOG", mDOG);
		engine->RegisterEnumValue("Set", "DOOR", mDOOR);
		engine->RegisterEnumValue("Set", "DRAGFLY", mDRAGFLY);
		engine->RegisterEnumValue("Set", "DRAGON", mDRAGON);

		engine->RegisterEnumValue("Set", "EVA", mEVA);
		engine->RegisterEnumValue("Set", "FACES", mFACES);

		engine->RegisterEnumValue("Set", "FATCHK", mFATCHK);
		engine->RegisterEnumValue("Set", "FENCER", mFENCER);
		engine->RegisterEnumValue("Set", "FISH", mFISH);
		engine->RegisterEnumValue("Set", "FLAG", mFLAG);
		engine->RegisterEnumValue("Set", "FLARE", mFLARE);
		engine->RegisterEnumValue("Set", "FONT", mFONT);
		engine->RegisterEnumValue("Set", "FROG", mFROG);
		engine->RegisterEnumValue("Set", "FRUITPLAT", mFRUITPLAT);
		engine->RegisterEnumValue("Set", "GEMRING", mGEMRING);
		engine->RegisterEnumValue("Set", "GLOVE", mGLOVE);
		engine->RegisterEnumValue("Set", "GRASSPLAT", mGRASSPLAT);
		engine->RegisterEnumValue("Set", "HATTER", mHATTER);
		engine->RegisterEnumValue("Set", "HELMUT", mHELMUT);

		engine->RegisterEnumValue("Set", "JAZZ", mJAZZ);
		engine->RegisterEnumValue("Set", "JAZZ3D", mJAZZ3D);

		engine->RegisterEnumValue("Set", "JUNGLEPOLE", mJUNGLEPOLE);
		engine->RegisterEnumValue("Set", "LABRAT", mLABRAT);
		engine->RegisterEnumValue("Set", "LIZARD", mLIZARD);
		engine->RegisterEnumValue("Set", "LORI", mLORI);
		engine->RegisterEnumValue("Set", "LORI2", mLORI2);

		engine->RegisterEnumValue("Set", "MENU", mMENU);
		engine->RegisterEnumValue("Set", "MENUFONT", mMENUFONT);

		engine->RegisterEnumValue("Set", "MONKEY", mMONKEY);
		engine->RegisterEnumValue("Set", "MOTH", mMOTH);

		engine->RegisterEnumValue("Set", "PICKUPS", mPICKUPS);
		engine->RegisterEnumValue("Set", "PINBALL", mPINBALL);
		engine->RegisterEnumValue("Set", "PINKPLAT", mPINKPLAT);
		engine->RegisterEnumValue("Set", "PSYCHPOLE", mPSYCHPOLE);
		engine->RegisterEnumValue("Set", "QUEEN", mQUEEN);
		engine->RegisterEnumValue("Set", "RAPIER", mRAPIER);
		engine->RegisterEnumValue("Set", "RAVEN", mRAVEN);
		engine->RegisterEnumValue("Set", "ROBOT", mROBOT);
		engine->RegisterEnumValue("Set", "ROCK", mROCK);
		engine->RegisterEnumValue("Set", "ROCKTURT", mROCKTURT);

		engine->RegisterEnumValue("Set", "SKELETON", mSKELETON);
		engine->RegisterEnumValue("Set", "SMALTREE", mSMALTREE);
		engine->RegisterEnumValue("Set", "SNOW", mSNOW);
		engine->RegisterEnumValue("Set", "SONCSHIP", mSONCSHIP);
		engine->RegisterEnumValue("Set", "SONICSHIP", mSONCSHIP); // Private/deprecated
		engine->RegisterEnumValue("Set", "SONICPLAT", mSONICPLAT);
		engine->RegisterEnumValue("Set", "SPARK", mSPARK);
		engine->RegisterEnumValue("Set", "SPAZ", mSPAZ);
		engine->RegisterEnumValue("Set", "SPAZ2", mSPAZ2);
		engine->RegisterEnumValue("Set", "SPAZ3D", mSPAZ3D);
		engine->RegisterEnumValue("Set", "SPIKEBOLL", mSPIKEBOLL);
		engine->RegisterEnumValue("Set", "SPIKEBOLL3D", mSPIKEBOLL3D);
		engine->RegisterEnumValue("Set", "SPIKEPLAT", mSPIKEPLAT);
		engine->RegisterEnumValue("Set", "SPRING", mSPRING);
		engine->RegisterEnumValue("Set", "STEAM", mSTEAM);

		engine->RegisterEnumValue("Set", "SUCKER", mSUCKER);
		engine->RegisterEnumValue("Set", "TUBETURT", mTUBETURT);
		engine->RegisterEnumValue("Set", "TUFBOSS", mTUFBOSS);
		engine->RegisterEnumValue("Set", "TUFTUR", mTUFTURT);
		engine->RegisterEnumValue("Set", "TURTLE", mTURTLE);
		engine->RegisterEnumValue("Set", "TWEEDLE", mTWEEDLE);
		engine->RegisterEnumValue("Set", "UTERUS", mUTERUS);
		engine->RegisterEnumValue("Set", "VINE", mVINE);
		engine->RegisterEnumValue("Set", "WARP10", mWARP10);
		engine->RegisterEnumValue("Set", "WARP100", mWARP100);
		engine->RegisterEnumValue("Set", "WARP20", mWARP20);
		engine->RegisterEnumValue("Set", "WARP50", mWARP50);

		engine->RegisterEnumValue("Set", "WITCH", mWITCH);
		engine->RegisterEnumValue("Set", "XBILSY", mXBILSY);
		engine->RegisterEnumValue("Set", "XLIZARD", mXLIZARD);
		engine->RegisterEnumValue("Set", "XTURTLE", mXTURTLE);
		engine->RegisterEnumValue("Set", "ZDOG", mZDOG);
		engine->RegisterEnumValue("Set", "ZSPARK", mZSPARK);
		engine->RegisterEnumValue("Set", "PLUS_AMMO", mZZAMMO);
		engine->RegisterEnumValue("Set", "PLUS_BETA", mZZBETA);
		engine->RegisterEnumValue("Set", "PLUS_COMMON", mZZCOMMON);
		engine->RegisterEnumValue("Set", "PLUS_CONTINUE", mZZCONTINUE);

		engine->RegisterEnumValue("Set", "PLUS_FONT", mZZFONT);
		engine->RegisterEnumValue("Set", "PLUS_MENUFONT", mZZMENUFONT);
		engine->RegisterEnumValue("Set", "PLUS_REPLACEMENTS", mZZREPLACEMENTS);
		engine->RegisterEnumValue("Set", "PLUS_RETICLES", mZZRETICLES);
		engine->RegisterEnumValue("Set", "PLUS_SCENERY", mZZSCENERY);
		engine->RegisterEnumValue("Set", "PLUS_WARP", mZZWARP);
		engine->RegisterGlobalFunction("Set get_CUSTOM(uint8)", JJ_FN(getCustomSetID));

		engine->SetDefaultNamespace("RABBIT");
		engine->RegisterEnum("Anim");
		engine->RegisterEnumValue("Anim", "AIRBOARD", mJAZZ_AIRBOARD);
		engine->RegisterEnumValue("Anim", "AIRBOARDTURN", mJAZZ_AIRBOARDTURN);
		engine->RegisterEnumValue("Anim", "BUTTSTOMPLAND", mJAZZ_BUTTSTOMPLAND);
		engine->RegisterEnumValue("Anim", "CORPSE", mJAZZ_CORPSE);
		engine->RegisterEnumValue("Anim", "DIE", mJAZZ_DIE);
		engine->RegisterEnumValue("Anim", "DIVE", mJAZZ_DIVE);
		engine->RegisterEnumValue("Anim", "DIVEFIREQUIT", mJAZZ_DIVEFIREQUIT);
		engine->RegisterEnumValue("Anim", "DIVEFIRERIGHT", mJAZZ_DIVEFIRERIGHT);
		engine->RegisterEnumValue("Anim", "DIVEUP", mJAZZ_DIVEUP);
		engine->RegisterEnumValue("Anim", "EARBRACHIATE", mJAZZ_EARBRACHIATE);
		engine->RegisterEnumValue("Anim", "ENDOFLEVEL", mJAZZ_ENDOFLEVEL);
		engine->RegisterEnumValue("Anim", "FALL", mJAZZ_FALL);
		engine->RegisterEnumValue("Anim", "FALLBUTTSTOMP", mJAZZ_FALLBUTTSTOMP);
		engine->RegisterEnumValue("Anim", "FALLLAND", mJAZZ_FALLLAND);
		engine->RegisterEnumValue("Anim", "FIRE", mJAZZ_FIRE);
		engine->RegisterEnumValue("Anim", "FIREUP", mJAZZ_FIREUP);
		engine->RegisterEnumValue("Anim", "FIREUPQUIT", mJAZZ_FIREUPQUIT);
		engine->RegisterEnumValue("Anim", "FROG", mJAZZ_FROG);
		engine->RegisterEnumValue("Anim", "HANGFIREQUIT", mJAZZ_HANGFIREQUIT);
		engine->RegisterEnumValue("Anim", "HANGFIREREST", mJAZZ_HANGFIREREST);
		engine->RegisterEnumValue("Anim", "HANGFIREUP", mJAZZ_HANGFIREUP);
		engine->RegisterEnumValue("Anim", "HANGIDLE1", mJAZZ_HANGIDLE1);
		engine->RegisterEnumValue("Anim", "HANGIDLE2", mJAZZ_HANGIDLE2);
		engine->RegisterEnumValue("Anim", "HANGINGFIREQUIT", mJAZZ_HANGINGFIREQUIT);
		engine->RegisterEnumValue("Anim", "HANGINGFIRERIGHT", mJAZZ_HANGINGFIRERIGHT);
		engine->RegisterEnumValue("Anim", "HELICOPTER", mJAZZ_HELICOPTER);
		engine->RegisterEnumValue("Anim", "HELICOPTERFIREQUIT", mJAZZ_HELICOPTERFIREQUIT);
		engine->RegisterEnumValue("Anim", "HELICOPTERFIRERIGHT", mJAZZ_HELICOPTERFIRERIGHT);
		engine->RegisterEnumValue("Anim", "HPOLE", mJAZZ_HPOLE);
		engine->RegisterEnumValue("Anim", "HURT", mJAZZ_HURT);
		engine->RegisterEnumValue("Anim", "IDLE1", mJAZZ_IDLE1);
		engine->RegisterEnumValue("Anim", "IDLE2", mJAZZ_IDLE2);
		engine->RegisterEnumValue("Anim", "IDLE3", mJAZZ_IDLE3);
		engine->RegisterEnumValue("Anim", "IDLE4", mJAZZ_IDLE4);
		engine->RegisterEnumValue("Anim", "IDLE5", mJAZZ_IDLE5);
		engine->RegisterEnumValue("Anim", "JUMPFIREQUIT", mJAZZ_JUMPFIREQUIT);
		engine->RegisterEnumValue("Anim", "JUMPFIRERIGHT", mJAZZ_JUMPFIRERIGHT);
		engine->RegisterEnumValue("Anim", "JUMPING1", mJAZZ_JUMPING1);
		engine->RegisterEnumValue("Anim", "JUMPING2", mJAZZ_JUMPING2);
		engine->RegisterEnumValue("Anim", "JUMPING3", mJAZZ_JUMPING3);
		engine->RegisterEnumValue("Anim", "LEDGEWIGGLE", mJAZZ_LEDGEWIGGLE);
		engine->RegisterEnumValue("Anim", "LIFT", mJAZZ_LIFT);
		engine->RegisterEnumValue("Anim", "LIFTJUMP", mJAZZ_LIFTJUMP);
		engine->RegisterEnumValue("Anim", "LIFTLAND", mJAZZ_LIFTLAND);
		engine->RegisterEnumValue("Anim", "LOOKUP", mJAZZ_LOOKUP);
		engine->RegisterEnumValue("Anim", "LOOPY", mJAZZ_LOOPY);
		engine->RegisterEnumValue("Anim", "PUSH", mJAZZ_PUSH);
		engine->RegisterEnumValue("Anim", "QUIT", mJAZZ_QUIT);
		engine->RegisterEnumValue("Anim", "REV1", mJAZZ_REV1);
		engine->RegisterEnumValue("Anim", "REV2", mJAZZ_REV2);
		engine->RegisterEnumValue("Anim", "REV3", mJAZZ_REV3);
		engine->RegisterEnumValue("Anim", "RIGHTFALL", mJAZZ_RIGHTFALL);
		engine->RegisterEnumValue("Anim", "RIGHTJUMP", mJAZZ_RIGHTJUMP);
		engine->RegisterEnumValue("Anim", "ROLLING", mJAZZ_ROLLING);
		engine->RegisterEnumValue("Anim", "RUN1", mJAZZ_RUN1);
		engine->RegisterEnumValue("Anim", "RUN2", mJAZZ_RUN2);
		engine->RegisterEnumValue("Anim", "RUN3", mJAZZ_RUN3);
		engine->RegisterEnumValue("Anim", "SKID1", mJAZZ_SKID1);
		engine->RegisterEnumValue("Anim", "SKID2", mJAZZ_SKID2);
		engine->RegisterEnumValue("Anim", "SKID3", mJAZZ_SKID3);
		engine->RegisterEnumValue("Anim", "SPRING", mJAZZ_SPRING);
		engine->RegisterEnumValue("Anim", "STAND", mJAZZ_STAND);
		engine->RegisterEnumValue("Anim", "STATIONARYJUMP", mJAZZ_STATIONARYJUMP);
		engine->RegisterEnumValue("Anim", "STATIONARYJUMPEND", mJAZZ_STATIONARYJUMPEND);
		engine->RegisterEnumValue("Anim", "STATIONARYJUMPSTART", mJAZZ_STATIONARYJUMPSTART);
		engine->RegisterEnumValue("Anim", "STONED", mJAZZ_STONED);
		engine->RegisterEnumValue("Anim", "SWIMDOWN", mJAZZ_SWIMDOWN);
		engine->RegisterEnumValue("Anim", "SWIMRIGHT", mJAZZ_SWIMRIGHT);
		engine->RegisterEnumValue("Anim", "SWIMTURN1", mJAZZ_SWIMTURN1);
		engine->RegisterEnumValue("Anim", "SWIMTURN2", mJAZZ_SWIMTURN2);
		engine->RegisterEnumValue("Anim", "SWIMUP", mJAZZ_SWIMUP);
		engine->RegisterEnumValue("Anim", "SWINGINGVINE", mJAZZ_SWINGINGVINE);
		engine->RegisterEnumValue("Anim", "TELEPORT", mJAZZ_TELEPORT);
		engine->RegisterEnumValue("Anim", "TELEPORTFALL", mJAZZ_TELEPORTFALL);
		engine->RegisterEnumValue("Anim", "TELEPORTFALLING", mJAZZ_TELEPORTFALLING);
		engine->RegisterEnumValue("Anim", "TELEPORTFALLTELEPORT", mJAZZ_TELEPORTFALLTELEPORT);
		engine->RegisterEnumValue("Anim", "TELEPORTSTAND", mJAZZ_TELEPORTSTAND);
		engine->RegisterEnumValue("Anim", "VPOLE", mJAZZ_VPOLE);

		// Create fake MLLE namespace, because "MLLE-Include-xxx.asc" includes are blocked
		engine->SetDefaultNamespace("MLLE");
		engine->RegisterGlobalFunction("jjSTREAM@ _WeaponData()", JJ_FN(mlleWeaponData));
		engine->RegisterGlobalFunction("jjLAYER@ GetLayer(const string &in name)", JJ_FN(jjLAYER::GetMlleLayer));
		engine->RegisterGlobalFunction("void ReapplyPalette()", JJ_FN(mlleReapplyPalette));
		engine->RegisterGlobalFunction("void SpawnOffgrids()", JJ_FN(mlleSpawnOffgrids));
		engine->RegisterGlobalFunction("void SpawnOffgridsLocal()", JJ_FN(mlleSpawnOffgridsLocal));
		engine->RegisterGlobalProperty("const jjPAL Palette", &jjBackupPalette);
	}

	void LevelScriptLoader::RegisterStandardFunctions(asIScriptEngine* engine, asIScriptModule* module)
	{
		int r;
		r = engine->RegisterGlobalFunction("int Random()", JJ_FNPR(asRandom, (), int)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("int Random(int)", JJ_FNPR(asRandom, (int), int)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float Random(float, float)", JJ_FNPR(asRandom, (float, float), float)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("void Print(const string &in)", JJ_FN(asScript)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("uint8 get_Difficulty()", JJ_FN(asGetDifficulty)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("bool get_IsReforged()", JJ_FN(asIsReforged)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("int get_LevelWidth()", JJ_FN(asGetLevelWidth)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("int get_LevelHeight()", JJ_FN(asGetLevelHeight)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float get_ElapsedFrames()", JJ_FN(asGetElapsedFrames)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float get_AmbientLight()", JJ_FN(asGetAmbientLight)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void set_AmbientLight(float)", JJ_FN(asSetAmbientLight)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("float get_WaterLevel()", JJ_FN(asGetWaterLevel)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void set_WaterLevel(float)", JJ_FN(asSetWaterLevel)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("void PreloadMetadata(const string &in)", JJ_FN(asPreloadMetadata)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void RegisterSpawnable(int, const string &in)", JJ_FN(asRegisterSpawnable)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void Spawn(int, int, int)", JJ_FN(asSpawnEvent)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void Spawn(int, int, int, const array<uint8> &in)", JJ_FN(asSpawnEventParams)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void Spawn(const string &in, int, int)", JJ_FN(asSpawnType)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void Spawn(const string &in, int, int, const array<uint8> &in)", JJ_FN(asSpawnTypeParams)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterGlobalFunction("void ChangeLevel(int, const string &in = string())", JJ_FN(asChangeLevel)); RETURN_ASSERT(r >= 0);
		//r = engine->RegisterGlobalFunction("void MusicPlay(const string &in)", asFUNCTION(asMusicPlay), asCALL_CDECL); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void ShowLevelText(const string &in)", JJ_FN(asShowLevelText)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterGlobalFunction("void SetWeather(uint8, uint8)", JJ_FN(asSetWeather)); RETURN_ASSERT(r >= 0);

		// Game-specific classes
		ScriptActorWrapper::RegisterFactory(engine, module);
		ScriptPlayerWrapper::RegisterFactory(engine);
	}

	void LevelScriptLoader::OverridePlayerInput(Actors::Player* player, PlayerAction action, bool value)
	{
		if (player == nullptr) {
			return;
		}

		// `_playerInputs` is only as wide as the local control schemes, but a multiplayer player index comes
		// from MpLevelHandler::FindFreePlayerId() and is not bounded by that at all - writing at such an index
		// would run off the end of the array. Remote players have no local input state to override anyway.
		std::int32_t playerIndex = player->GetPlayerIndex();
		if (playerIndex < 0 || playerIndex >= ControlScheme::MaxSupportedPlayers) {
			return;
		}

		// Written straight into the state the input was collected into, rather than kept as a separate
		// override: the collection happens once at the start of the frame and everything downstream
		// (PlayerActionPressed(), PlayerActionHit(), PlayerHorizontalMovement()) reads it from here, so a
		// script tick that runs afterwards is simply the last word on what was pressed. It also means the
		// press/release edges keep working, because next frame's PressedActionsLast comes from this.
		auto& input = _levelHandler->_playerInputs[playerIndex];
		std::uint64_t bit = (1ull << (std::int32_t)action);
		if (value) {
			input.PressedActions |= bit;
		} else {
			input.PressedActions &= ~bit;
		}

		// The directions are also read as an axis, which is what the movement code actually uses, so the two
		// representations have to be kept in step. Both directions are re-read from the bitmask rather than
		// derived from the one action being written: a script that releases one direction while the other is
		// still held ("p.keyRight = true; p.keyLeft = false;") would otherwise zero the whole axis and stop
		// the player dead, and the outcome would depend on the order the two properties were assigned.
		switch (action) {
			case PlayerAction::Left:
			case PlayerAction::Right:
				input.RequiredMovement.X = ((input.PressedActions & (1ull << (std::int32_t)PlayerAction::Right)) != 0
					? 1.0f
					: ((input.PressedActions & (1ull << (std::int32_t)PlayerAction::Left)) != 0 ? -1.0f : 0.0f));
				break;
			case PlayerAction::Up:
			case PlayerAction::Down:
				input.RequiredMovement.Y = ((input.PressedActions & (1ull << (std::int32_t)PlayerAction::Down)) != 0
					? 1.0f
					: ((input.PressedActions & (1ull << (std::int32_t)PlayerAction::Up)) != 0 ? -1.0f : 0.0f));
				break;
		}
	}

	jjPLAYER* LevelScriptLoader::GetPlayerBackingStore(Actors::Player* player)
	{
		auto it = _playerBackingStore.find(player->GetPlayerIndex());
		if (it != _playerBackingStore.end()) {
			it->second->SyncPropertiesToBackingStore();
			return it->second.get();
		}

		auto [result, success] = _playerBackingStore.emplace(player->GetPlayerIndex(), std::make_unique<jjPLAYER>(this, player));
		DEATH_DEBUG_ASSERT(success);
		result->second->SyncPropertiesToBackingStore();
		return result->second.get();
	}

	jjPLAYER* LevelScriptLoader::GetPlayerBackingStore(std::int32_t playerIndex)
	{
		std::uint8_t playerIndex8 = (std::uint8_t)playerIndex;
		auto it = _playerBackingStore.find(playerIndex8);
		if (it != _playerBackingStore.end() && it->second->_player == nullptr) {
			// a stand-in for an empty slot (scripts may hold it: jjPLAYER isn't counted) becomes the player who joined
			auto** joined = std::find_if(_levelHandler->_players.begin(), _levelHandler->_players.end(), [playerIndex8](Actors::Player* p) {
				return (p->GetPlayerIndex() == playerIndex8);
			});
			if (joined == _levelHandler->_players.end()) {
				return it->second.get();
			}
			jjPLAYER* p = it->second.get();
			p->_player = *joined;
			p->_slot = -1;
			p->isLocal = true;
			p->isActive = true;
			p->charOrig = jjPLAYER(this, *joined).charOrig;
		}
		if (it != _playerBackingStore.end()) {
			it->second->SyncPropertiesToBackingStore();
			return it->second.get();
		}

		auto& players = _levelHandler->_players;
		auto** pp = std::find_if(players.begin(), players.end(), [playerIndex8](Actors::Player* p) {
			return (p->GetPlayerIndex() == playerIndex8);
		});
		if (pp == players.end()) {
			// JJ2+ has 32 slots; one without a player reads zeros (its number, weapon 1, and Spaz as the original
			// character in slot 1, JJ2's second local player: measured in 6.6d, `st50`) and changes nothing
			if (playerIndex8 >= 32) {
				return nullptr;
			}
			auto [result, success] = _playerBackingStore.emplace(playerIndex8, std::make_unique<jjPLAYER>(this, nullptr));
			jjPLAYER* p = result->second.get();
			p->_slot = playerIndex8;
			p->isLocal = false;
			p->isActive = false;
			p->charOrig = (playerIndex8 == 1 ? mSPAZ : 0);
			return p;
		}

		auto [result, success] = _playerBackingStore.emplace(playerIndex8, std::make_unique<jjPLAYER>(this, *pp));
		DEATH_DEBUG_ASSERT(success);
		result->second->SyncPropertiesToBackingStore();
		return result->second.get();
	}

	Actors::ActorBase* LevelScriptLoader::CreateActorInstance(StringView typeName)
	{
		auto nullTerminatedTypeName = String::nullTerminatedView(typeName);

		// Create an instance of the ActorBase script class that inherits from the ScriptActorWrapper C++ class
		asITypeInfo* typeInfo = GetMainModule()->GetTypeInfoByName(nullTerminatedTypeName.data());
		if (typeInfo == nullptr) {
			return nullptr;
		}

		asIScriptObject* obj = static_cast<asIScriptObject*>(GetEngine()->CreateScriptObject(typeInfo));

		// Get the pointer to the C++ side of the ActorBase class
		ScriptActorWrapper* obj2 = *static_cast<ScriptActorWrapper**>(obj->GetAddressOfProperty(0));

		// Increase the reference count to the C++ object, as this is what will be used to control the life time of the object from the application side 
		obj2->AddRef();

		// Release the reference to the script side
		obj->Release();

		return obj2;
	}

	ArrayView<Actors::Player* const> LevelScriptLoader::GetPlayers() const
	{
		return _levelHandler->_players;
	}

	uint8_t LevelScriptLoader::asGetDifficulty()
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return (uint8_t)_this->_levelHandler->_difficulty;
	}

	bool LevelScriptLoader::asIsReforged()
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return (uint8_t)_this->_levelHandler->_isReforged;
	}

	int LevelScriptLoader::asGetLevelWidth()
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->_tileMap->GetLevelBounds().X;
	}

	int LevelScriptLoader::asGetLevelHeight()
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->_tileMap->GetLevelBounds().Y;
	}

	float LevelScriptLoader::asGetElapsedFrames()
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->_elapsedFrames;
	}

	float LevelScriptLoader::asGetAmbientLight()
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		// TODO: Viewports
		return _this->_levelHandler->_defaultAmbientLight.W;
	}

	void LevelScriptLoader::asSetAmbientLight(float value)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		// TODO: Viewports
		_this->_levelHandler->_defaultAmbientLight.W = value;
	}

	float LevelScriptLoader::asGetWaterLevel()
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		return _this->_levelHandler->_waterLevel;
	}

	void LevelScriptLoader::asSetWaterLevel(float value)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->_waterLevel = value;
		_this->_levelHandler->_waterMoving = false;
	}

	void LevelScriptLoader::asPreloadMetadata(const String& path)
	{
		ContentResolver::Get().PreloadMetadataAsync(path);
	}

	void LevelScriptLoader::asRegisterSpawnable(std::int32_t eventType, const String& typeName)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();

		asITypeInfo* typeInfo = _this->GetMainModule()->GetTypeInfoByName(typeName.data());
		if (typeInfo == nullptr) {
			return;
		}

		bool added = _this->_eventTypeToTypeInfo.emplace(eventType, typeInfo).second;
		if (added) {
			_this->_levelHandler->EventSpawner()->RegisterSpawnable((EventType)eventType, asRegisterSpawnableCallback);
		}
	}

	std::shared_ptr<Actors::ActorBase> LevelScriptLoader::asRegisterSpawnableCallback(const Actors::ActorActivationDetails& details)
	{
		if (auto* levelHandler = runtime_cast<LevelHandler>(details.LevelHandler)) {
			auto _this = levelHandler->_scripts.get();
			// Spawn() function with custom event cannot be used in OnLevelLoad(), because _scripts is not assigned yet
			if (_this != nullptr) {
				auto it = _this->_eventTypeToTypeInfo.find((int)details.Type);
				if (it != _this->_eventTypeToTypeInfo.end()) {
					asIScriptObject* obj = static_cast<asIScriptObject*>(_this->GetEngine()->CreateScriptObject(it->second));
					ScriptActorWrapper* obj2 = *static_cast<ScriptActorWrapper**>(obj->GetAddressOfProperty(0));
					obj2->AddRef();
					obj->Release();
					obj2->OnActivated(details);
					return std::shared_ptr<Actors::ActorBase>(obj2);
				}
			}
		}
		return nullptr;
	}

	void LevelScriptLoader::asSpawnEvent(std::int32_t eventType, std::int32_t x, std::int32_t y)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();

		uint8_t spawnParams[Events::EventSpawner::SpawnParamsSize] { };
		auto actor = _this->_levelHandler->EventSpawner()->SpawnEvent((EventType)eventType, spawnParams, Actors::ActorState::None, Vector3i(x, y, ILevelHandler::MainPlaneZ));
		if (actor != nullptr) {
			_this->_levelHandler->AddActor(actor);
		}
	}

	void LevelScriptLoader::asSpawnEventParams(std::int32_t eventType, std::int32_t x, std::int32_t y, const CScriptArray& eventParams)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();

		uint8_t spawnParams[Events::EventSpawner::SpawnParamsSize] { };
		int size = eventParams.GetSize();
		std::memcpy(spawnParams, eventParams.At(0), size);

		auto actor = _this->_levelHandler->EventSpawner()->SpawnEvent((EventType)eventType, spawnParams, Actors::ActorState::None, Vector3i(x, y, ILevelHandler::MainPlaneZ));
		if (actor != nullptr) {
			_this->_levelHandler->AddActor(actor);
		}
	}

	void LevelScriptLoader::asSpawnType(const String& typeName, std::int32_t x, std::int32_t y)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();

		auto actor = _this->CreateActorInstance(typeName);
		if (actor == nullptr) {
			return;
		}

		uint8_t spawnParams[Events::EventSpawner::SpawnParamsSize] { };
		actor->OnActivated(Actors::ActorActivationDetails(
			_this->_levelHandler,
			Vector3i(x, y, ILevelHandler::MainPlaneZ),
			spawnParams
		));
		_this->_levelHandler->AddActor(std::shared_ptr<Actors::ActorBase>(actor));
	}

	void LevelScriptLoader::asSpawnTypeParams(const String& typeName, std::int32_t x, std::int32_t y, const CScriptArray& eventParams)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();

		auto actor = _this->CreateActorInstance(typeName);
		if (actor == nullptr) {
			return;
		}

		uint8_t spawnParams[Events::EventSpawner::SpawnParamsSize] { };
		int size = eventParams.GetSize();
		std::memcpy(spawnParams, eventParams.At(0), size);

		actor->OnActivated(Actors::ActorActivationDetails(
			_this->_levelHandler,
			Vector3i(x, y, ILevelHandler::MainPlaneZ),
			spawnParams
		));
		_this->_levelHandler->AddActor(std::shared_ptr<Actors::ActorBase>(actor));
	}

	void LevelScriptLoader::asChangeLevel(std::int32_t exitType, const String& path)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->BeginLevelChange(nullptr, (ExitType)exitType, path);
	}

	void LevelScriptLoader::asShowLevelText(const String& text)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->ShowLevelText(text);
	}

	void LevelScriptLoader::asSetWeather(std::uint8_t weatherType, std::uint8_t intensity)
	{
		auto _this = ScriptLoader::FromActiveContext<LevelScriptLoader>();
		_this->_levelHandler->SetWeather((WeatherType)weatherType, intensity);
	}
}

#endif