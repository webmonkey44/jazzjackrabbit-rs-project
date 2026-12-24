#if defined(WITH_ANGELSCRIPT)

#include "ScriptPlayerWrapper.h"
#include "ScriptGeneric.h"
#include "LevelScriptLoader.h"
#include "RegisterArray.h"
#include "../ILevelHandler.h"

using namespace Jazz2::Actors;

#define AsClassName "Player"

namespace Jazz2::Scripting
{
	ScriptPlayerWrapper::ScriptPlayerWrapper(LevelScriptLoader* levelScripts, std::int32_t playerIndex)
		: _levelScripts(levelScripts), _refCount(1)
	{
		auto players = levelScripts->GetPlayers();
		_player = (playerIndex < players.size() ? players[playerIndex] : nullptr);
	}

	ScriptPlayerWrapper::ScriptPlayerWrapper(LevelScriptLoader* levelScripts, Player* player)
		: _levelScripts(levelScripts), _refCount(1), _player(player)
	{
	}

	ScriptPlayerWrapper::~ScriptPlayerWrapper()
	{
	}

	void ScriptPlayerWrapper::RegisterFactory(asIScriptEngine* engine)
	{
		std::int32_t r;
		r = engine->RegisterObjectType(AsClassName, 0, asOBJ_REF); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectBehaviour(AsClassName, asBEHAVE_FACTORY, AsClassName " @f(int = 0)", JJ_FN(ScriptPlayerWrapper::Factory)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectBehaviour(AsClassName, asBEHAVE_ADDREF, "void f()", JJ_METHOD(ScriptPlayerWrapper, AddRef)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectBehaviour(AsClassName, asBEHAVE_RELEASE, "void f()", JJ_METHOD(ScriptPlayerWrapper, Release)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, AsClassName " &opAssign(const " AsClassName " &in)", JJ_METHOD(ScriptPlayerWrapper, operator=)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterObjectMethod(AsClassName, "bool get_IsInGame() const property", JJ_METHOD(ScriptPlayerWrapper, asIsInGame)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "int get_GetIndex() const property", JJ_METHOD(ScriptPlayerWrapper, asGetIndex)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "int get_GetPlayerType() const property", JJ_METHOD(ScriptPlayerWrapper, asGetPlayerType)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "float get_X() const property", JJ_METHOD(ScriptPlayerWrapper, asGetX)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "float get_Y() const property", JJ_METHOD(ScriptPlayerWrapper, asGetY)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "float get_SpeedX() const property", JJ_METHOD(ScriptPlayerWrapper, asGetSpeedX)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "float get_SpeedY() const property", JJ_METHOD(ScriptPlayerWrapper, asGetSpeedY)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "int get_Health() const property", JJ_METHOD(ScriptPlayerWrapper, asGetHealth)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "int get_Lives() const property", JJ_METHOD(ScriptPlayerWrapper, asGetLives)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "int get_FoodEaten() const property", JJ_METHOD(ScriptPlayerWrapper, asGetFoodEaten)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "int get_Score() const property", JJ_METHOD(ScriptPlayerWrapper, asGetScore)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void set_Score(int) property", JJ_METHOD(ScriptPlayerWrapper, asSetScore)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "uint16 get_Layer() const property", JJ_METHOD(ScriptPlayerWrapper, asGetLayer)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void set_Layer(uint16) property", JJ_METHOD(ScriptPlayerWrapper, asSetLayer)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "bool get_WeaponAllowed() const property", JJ_METHOD(ScriptPlayerWrapper, asGetWeaponAllowed)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void set_WeaponAllowed(bool) property", JJ_METHOD(ScriptPlayerWrapper, asSetWeaponAllowed)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "int get_WeaponAmmo(int) const property", JJ_METHOD(ScriptPlayerWrapper, asGetWeaponAmmo)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void set_WeaponAmmo(int, int) property", JJ_METHOD(ScriptPlayerWrapper, asSetWeaponAmmo)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterObjectMethod(AsClassName, "void DecreaseHealth(int)", JJ_METHOD(ScriptPlayerWrapper, asDecreaseHealth)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void MoveTo(float, float)", JJ_METHOD(ScriptPlayerWrapper, asMoveTo)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void WarpTo(float, float)", JJ_METHOD(ScriptPlayerWrapper, asWarpTo)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void MoveBy(float, float)", JJ_METHOD(ScriptPlayerWrapper, asMoveBy)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void PlaySfx(const string &in, float = 1.0, float = 1.0)", JJ_METHOD(ScriptPlayerWrapper, asPlaySfx)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void SetAnimation(int)", JJ_METHOD(ScriptPlayerWrapper, asSetAnimationState)); RETURN_ASSERT(r >= 0);

		r = engine->RegisterObjectMethod(AsClassName, "void MorphTo(int)", JJ_METHOD(ScriptPlayerWrapper, asMorphTo)); RETURN_ASSERT(r >= 0);
		r = engine->RegisterObjectMethod(AsClassName, "void MorphRevert()", JJ_METHOD(ScriptPlayerWrapper, asMorphRevert)); RETURN_ASSERT(r >= 0);
	}

	ScriptPlayerWrapper* ScriptPlayerWrapper::Factory(std::int32_t playerIndex)
	{
		auto owner = ScriptLoader::FromActiveContext<LevelScriptLoader>();

		void* mem = asAllocMem(sizeof(ScriptPlayerWrapper));
		return new(mem) ScriptPlayerWrapper(owner, playerIndex);
	}

	void ScriptPlayerWrapper::AddRef()
	{
		_refCount++;
	}

	void ScriptPlayerWrapper::Release()
	{
		if (--_refCount == 0) {
			this->~ScriptPlayerWrapper();
			asFreeMem(this);
		}
	}

	bool ScriptPlayerWrapper::asIsInGame() const
	{
		return (_player != nullptr);
	}

	std::int32_t ScriptPlayerWrapper::asGetIndex() const
	{
		return (_player != nullptr ? _player->_playerIndex : -1);
	}

	std::int32_t ScriptPlayerWrapper::asGetPlayerType() const
	{
		return (_player != nullptr ? (std::int32_t)_player->_playerType : -1);
	}

	float ScriptPlayerWrapper::asGetX() const
	{
		return (_player != nullptr ? _player->_pos.X : -1);
	}

	float ScriptPlayerWrapper::asGetY() const
	{
		return (_player != nullptr ? _player->_pos.Y : -1);
	}

	float ScriptPlayerWrapper::asGetSpeedX() const
	{
		return (_player != nullptr ? _player->_speed.X : -1);
	}

	float ScriptPlayerWrapper::asGetSpeedY() const
	{
		return (_player != nullptr ? _player->_speed.Y : -1);
	}

	std::int32_t ScriptPlayerWrapper::asGetHealth() const
	{
		return (_player != nullptr ? _player->_health : -1);
	}

	std::int32_t ScriptPlayerWrapper::asGetLives() const
	{
		return (_player != nullptr ? _player->_lives : -1);
	}

	std::int32_t ScriptPlayerWrapper::asGetFoodEaten() const
	{
		return (_player != nullptr ? _player->_inventory.FoodEaten : -1);
	}

	std::int32_t ScriptPlayerWrapper::asGetScore() const
	{
		return (_player != nullptr ? _player->_score : -1);
	}

	void ScriptPlayerWrapper::asSetScore(int value)
	{
		if (_player != nullptr) {
			_player->_score = value;
		}
	}

	std::uint16_t ScriptPlayerWrapper::asGetLayer() const
	{
		return (_player != nullptr ? _player->_renderer.layer() : 0);
	}

	void ScriptPlayerWrapper::asSetLayer(std::uint16_t value)
	{
		if (_player != nullptr) {
			_player->_renderer.setLayer(value);
		}
	}

	bool ScriptPlayerWrapper::asGetWeaponAllowed() const
	{
		return (_player != nullptr && _player->_weaponAllowed);
	}

	void ScriptPlayerWrapper::asSetWeaponAllowed(bool value)
	{
		if (_player != nullptr) {
			_player->_weaponAllowed = value;
		}
	}

	std::int32_t ScriptPlayerWrapper::asGetWeaponAmmo(std::int32_t weaponType) const
	{
		return (_player != nullptr && weaponType >= 0 && weaponType < (std::int32_t)WeaponType::Count ? _player->_inventory.WeaponAmmo[weaponType] : -1);
	}

	void ScriptPlayerWrapper::asSetWeaponAmmo(std::int32_t weaponType, std::int32_t value)
	{
		if (_player != nullptr && weaponType >= 0 && weaponType < (std::int32_t)WeaponType::Count) {
			_player->_inventory.WeaponAmmo[weaponType] = value;
		}
	}

	void ScriptPlayerWrapper::asDecreaseHealth(std::int32_t amount)
	{
		if (_player != nullptr) {
			_player->DecreaseHealth(amount);
		}
	}

	void ScriptPlayerWrapper::asMoveTo(float x, float y)
	{
		if (_player != nullptr) {
			_player->WarpToPosition(Vector2f(x, y), WarpFlags::Fast);
		}
	}

	void ScriptPlayerWrapper::asWarpTo(float x, float y)
	{
		if (_player != nullptr) {
			_player->WarpToPosition(Vector2f(x, y), WarpFlags::Default);
		}
	}

	void ScriptPlayerWrapper::asMoveBy(float x, float y)
	{
		if (_player != nullptr) {
			_player->WarpToPosition(Vector2f(_player->_pos.X + x, _player->_pos.Y + y), WarpFlags::Fast);
		}
	}

	void ScriptPlayerWrapper::asPlaySfx(const String& identifier, float gain, float pitch)
	{
		if (_player != nullptr) {
			_player->PlayPlayerSfx(identifier, gain, pitch);
		}
	}

	void ScriptPlayerWrapper::asSetAnimationState(std::int32_t state)
	{
		if (_player != nullptr) {
			_player->SetAnimation((AnimState)state);
		}
	}

	void ScriptPlayerWrapper::asMorphTo(std::int32_t playerType)
	{
		if (_player != nullptr) {
			_player->MorphTo((PlayerType)playerType);
		}
	}

	void ScriptPlayerWrapper::asMorphRevert()
	{
		if (_player != nullptr) {
			_player->MorphRevert();
		}
	}
}

#endif