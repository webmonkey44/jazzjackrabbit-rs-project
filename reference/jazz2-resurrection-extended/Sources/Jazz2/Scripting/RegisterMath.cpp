#if defined(WITH_ANGELSCRIPT)

#include "RegisterMath.h"
#include "ScriptGeneric.h"
#include "../../Main.h"
#include "../../nCine/Primitives/Colorf.h"
#include "../../nCine/Primitives/Vector2.h"
#include "../../nCine/Primitives/Vector3.h"
#include "../../nCine/Primitives/Vector4.h"

#include <cstring>
#include <new>

#include <Containers/String.h>

using namespace Death::Containers;
using namespace nCine;

namespace Jazz2::Scripting
{
	void RegisterMembers_Vector2i(asIScriptEngine* engine, const char* className)
	{
		engine->RegisterObjectMethod(className, "int get_length() const", JJ_METHODPR(Vector2i, Length, () const, std::int32_t));
		engine->RegisterObjectMethod(className, "vec2i opMul(int) const", JJ_METHODPR(Vector2i, operator*, (std::int32_t) const, Vector2i));
		engine->RegisterObjectMethod(className, "vec2i opMul(const vec2i&in) const", JJ_METHODPR(Vector2i, operator*, (const Vector2i&) const, Vector2i));
		engine->RegisterObjectMethod(className, "vec2i& opMulAssign(int)", JJ_METHODPR(Vector2i, operator*=, (std::int32_t), Vector2i&));
		engine->RegisterObjectMethod(className, "vec2i& opMulAssign(const vec2i&in)", JJ_METHODPR(Vector2i, operator*=, (const Vector2i&), Vector2i&));
		engine->RegisterObjectMethod(className, "vec2i opAdd(const vec2i&in) const", JJ_METHODPR(Vector2i, operator+, (const Vector2i&) const, Vector2i));
		engine->RegisterObjectMethod(className, "vec2i& opAddAssign(const vec2i&in)", JJ_METHODPR(Vector2i, operator+=, (const Vector2i&), Vector2i&));
		engine->RegisterObjectMethod(className, "vec2i opNeg() const", JJ_METHODPR(Vector2i, operator-, () const, Vector2i));
		engine->RegisterObjectMethod(className, "vec2i opSub(const vec2i&in) const", JJ_METHODPR(Vector2i, operator-, (const Vector2i&) const, Vector2i));
		engine->RegisterObjectMethod(className, "vec2i& opSubAssign(const vec2i&in)", JJ_METHODPR(Vector2i, operator-=, (const Vector2i&), Vector2i&));
		engine->RegisterObjectMethod(className, "vec2i opDiv(int) const", JJ_METHODPR(Vector2i, operator/, (std::int32_t) const, Vector2i));
		engine->RegisterObjectMethod(className, "vec2i opDiv(const vec2i&in) const", JJ_METHODPR(Vector2i, operator/, (const Vector2i&) const, Vector2i));
		engine->RegisterObjectMethod(className, "vec2i& opDivAssign(int)", JJ_METHODPR(Vector2i, operator/=, (std::int32_t), Vector2i&));
		engine->RegisterObjectMethod(className, "vec2i& opDivAssign(const vec2i&in)", JJ_METHODPR(Vector2i, operator/=, (const Vector2i&), Vector2i&));
		engine->RegisterObjectMethod(className, "vec2i& opAssign(const vec2i&in)", JJ_METHODPR(Vector2i, operator=, (const Vector2i&), Vector2i&));
		engine->RegisterObjectMethod(className, "bool opEquals(const vec2i&in) const", JJ_METHODPR(Vector2i, operator==, (const Vector2i&) const, bool));

		engine->RegisterObjectProperty(className, "int x", offsetof(Vector2i, X));
		engine->RegisterObjectProperty(className, "int y", offsetof(Vector2i, Y));
	}

	void RegisterMembers_Vector3i(asIScriptEngine* engine, const char* className)
	{
		engine->RegisterObjectMethod(className, "int get_length() const", JJ_METHODPR(Vector3i, Length, () const, std::int32_t));
		engine->RegisterObjectMethod(className, "vec3i opMul(int) const", JJ_METHODPR(Vector3i, operator*, (std::int32_t) const, Vector3i));
		engine->RegisterObjectMethod(className, "vec3i opMul(const vec3i&in) const", JJ_METHODPR(Vector3i, operator*, (const Vector3i&) const, Vector3i));
		engine->RegisterObjectMethod(className, "vec3i& opMulAssign(int)", JJ_METHODPR(Vector3i, operator*=, (std::int32_t), Vector3i&));
		engine->RegisterObjectMethod(className, "vec3i& opMulAssign(const vec3i&in)", JJ_METHODPR(Vector3i, operator*=, (const Vector3i&), Vector3i&));
		engine->RegisterObjectMethod(className, "vec3i opAdd(const vec3i&in) const", JJ_METHODPR(Vector3i, operator+, (const Vector3i&) const, Vector3i));
		engine->RegisterObjectMethod(className, "vec3i& opAddAssign(const vec3i&in)", JJ_METHODPR(Vector3i, operator+=, (const Vector3i&), Vector3i&));
		engine->RegisterObjectMethod(className, "vec3i opNeg() const", JJ_METHODPR(Vector3i, operator-, () const, Vector3i));
		engine->RegisterObjectMethod(className, "vec3i opSub(const vec3i&in) const", JJ_METHODPR(Vector3i, operator-, (const Vector3i&) const, Vector3i));
		engine->RegisterObjectMethod(className, "vec3i& opSubAssign(const vec3i&in)", JJ_METHODPR(Vector3i, operator-=, (const Vector3i&), Vector3i&));
		engine->RegisterObjectMethod(className, "vec3i opDiv(int) const", JJ_METHODPR(Vector3i, operator/, (std::int32_t) const, Vector3i));
		engine->RegisterObjectMethod(className, "vec3i opDiv(const vec3i&in) const", JJ_METHODPR(Vector3i, operator/, (const Vector3i&) const, Vector3i));
		engine->RegisterObjectMethod(className, "vec3i& opDivAssign(int)", JJ_METHODPR(Vector3i, operator/=, (std::int32_t), Vector3i&));
		engine->RegisterObjectMethod(className, "vec3i& opDivAssign(const vec3i&in)", JJ_METHODPR(Vector3i, operator/=, (const Vector3i&), Vector3i&));
		engine->RegisterObjectMethod(className, "vec3i& opAssign(const vec3i&in)", JJ_METHODPR(Vector3i, operator=, (const Vector3i&), Vector3i&));
		engine->RegisterObjectMethod(className, "bool opEquals(const vec3i&in) const", JJ_METHODPR(Vector3i, operator==, (const Vector3i&) const, bool));

		engine->RegisterObjectProperty(className, "int x", offsetof(Vector3i, X));
		engine->RegisterObjectProperty(className, "int y", offsetof(Vector3i, Y));
		engine->RegisterObjectProperty(className, "int z", offsetof(Vector3i, Z));
	}

	void RegisterMembers_Vector4i(asIScriptEngine* engine, const char* className)
	{
		engine->RegisterObjectMethod(className, "int get_length() const", JJ_METHODPR(Vector4i, Length, () const, std::int32_t));
		engine->RegisterObjectMethod(className, "vec4i opMul(int) const", JJ_METHODPR(Vector4i, operator*, (std::int32_t) const, Vector4i));
		engine->RegisterObjectMethod(className, "vec4i opMul(const vec4i&in) const", JJ_METHODPR(Vector4i, operator*, (const Vector4i&) const, Vector4i));
		engine->RegisterObjectMethod(className, "vec4i& opMulAssign(int)", JJ_METHODPR(Vector4i, operator*=, (std::int32_t), Vector4i&));
		engine->RegisterObjectMethod(className, "vec4i& opMulAssign(const vec4i&in)", JJ_METHODPR(Vector4i, operator*=, (const Vector4i&), Vector4i&));
		engine->RegisterObjectMethod(className, "vec4i opAdd(const vec4i&in) const", JJ_METHODPR(Vector4i, operator+, (const Vector4i&) const, Vector4i));
		engine->RegisterObjectMethod(className, "vec4i& opAddAssign(const vec4i&in)", JJ_METHODPR(Vector4i, operator+=, (const Vector4i&), Vector4i&));
		engine->RegisterObjectMethod(className, "vec4i opNeg() const", JJ_METHODPR(Vector4i, operator-, () const, Vector4i));
		engine->RegisterObjectMethod(className, "vec4i opSub(const vec4i&in) const", JJ_METHODPR(Vector4i, operator-, (const Vector4i&) const, Vector4i));
		engine->RegisterObjectMethod(className, "vec4i& opSubAssign(const vec4i&in)", JJ_METHODPR(Vector4i, operator-=, (const Vector4i&), Vector4i&));
		engine->RegisterObjectMethod(className, "vec4i opDiv(int) const", JJ_METHODPR(Vector4i, operator/, (std::int32_t) const, Vector4i));
		engine->RegisterObjectMethod(className, "vec4i opDiv(const vec4i&in) const", JJ_METHODPR(Vector4i, operator/, (const Vector4i&) const, Vector4i));
		engine->RegisterObjectMethod(className, "vec4i& opDivAssign(int)", JJ_METHODPR(Vector4i, operator/=, (std::int32_t), Vector4i&));
		engine->RegisterObjectMethod(className, "vec4i& opDivAssign(const vec4i&in)", JJ_METHODPR(Vector4i, operator/=, (const Vector4i&), Vector4i&));
		engine->RegisterObjectMethod(className, "vec4i& opAssign(const vec4i&in)", JJ_METHODPR(Vector4i, operator=, (const Vector4i&), Vector4i&));
		engine->RegisterObjectMethod(className, "bool opEquals(const vec4i&in) const", JJ_METHODPR(Vector4i, operator==, (const Vector4i&) const, bool));

		engine->RegisterObjectProperty(className, "int x", offsetof(Vector4i, X));
		engine->RegisterObjectProperty(className, "int y", offsetof(Vector4i, Y));
		engine->RegisterObjectProperty(className, "int z", offsetof(Vector4i, Z));
		engine->RegisterObjectProperty(className, "int w", offsetof(Vector4i, W));
	}

	void RegisterMembers_Vector2f(asIScriptEngine* engine, const char* className)
	{
		engine->RegisterObjectMethod(className, "float get_length() const", JJ_METHODPR(Vector2f, Length, () const, float));
		engine->RegisterObjectMethod(className, "float get_lengthSquared() const", JJ_METHODPR(Vector2f, SqrLength, () const, float));
		engine->RegisterObjectMethod(className, "void normalize()", JJ_METHODPR(Vector2f, Normalize, (), Vector2f&));
		engine->RegisterObjectMethod(className, "vec2 normalized() const", JJ_METHODPR(Vector2f, Normalized, () const, Vector2f));
		engine->RegisterObjectMethod(className, "vec2 opMul(float) const", JJ_METHODPR(Vector2f, operator*, (float) const, Vector2f));
		engine->RegisterObjectMethod(className, "vec2 opMul(const vec2&in) const", JJ_METHODPR(Vector2f, operator*, (const Vector2f&) const, Vector2f));
		engine->RegisterObjectMethod(className, "vec2& opMulAssign(float)", JJ_METHODPR(Vector2f, operator*=, (float), Vector2f&));
		engine->RegisterObjectMethod(className, "vec2& opMulAssign(const vec2&in)", JJ_METHODPR(Vector2f, operator*=, (const Vector2f&), Vector2f&));
		engine->RegisterObjectMethod(className, "vec2 opAdd(const vec2&in) const", JJ_METHODPR(Vector2f, operator+, (const Vector2f&) const, Vector2f));
		engine->RegisterObjectMethod(className, "vec2& opAddAssign(const vec2&in)", JJ_METHODPR(Vector2f, operator+=, (const Vector2f&), Vector2f&));
		engine->RegisterObjectMethod(className, "vec2 opNeg() const", JJ_METHODPR(Vector2f, operator-, () const, Vector2f));
		engine->RegisterObjectMethod(className, "vec2 opSub(const vec2&in) const", JJ_METHODPR(Vector2f, operator-, (const Vector2f&) const, Vector2f));
		engine->RegisterObjectMethod(className, "vec2& opSubAssign(const vec2&in)", JJ_METHODPR(Vector2f, operator-=, (const Vector2f&), Vector2f&));
		engine->RegisterObjectMethod(className, "vec2 opDiv(float) const", JJ_METHODPR(Vector2f, operator/, (float) const, Vector2f));
		engine->RegisterObjectMethod(className, "vec2 opDiv(const vec2&in) const", JJ_METHODPR(Vector2f, operator/, (const Vector2f&) const, Vector2f));
		engine->RegisterObjectMethod(className, "vec2& opDivAssign(float)", JJ_METHODPR(Vector2f, operator/=, (float), Vector2f&));
		engine->RegisterObjectMethod(className, "vec2& opDivAssign(const vec2&in)", JJ_METHODPR(Vector2f, operator/=, (const Vector2f&), Vector2f&));
		engine->RegisterObjectMethod(className, "vec2& opAssign(const vec2&in)", JJ_METHODPR(Vector2f, operator=, (const Vector2f&), Vector2f&));
		engine->RegisterObjectMethod(className, "bool opEquals(const vec2&in) const", JJ_METHODPR(Vector2f, operator==, (const Vector2f&) const, bool));

		engine->RegisterObjectProperty(className, "float x", offsetof(Vector2f, X));
		engine->RegisterObjectProperty(className, "float y", offsetof(Vector2f, Y));
	}

	void RegisterMembers_Vector3f(asIScriptEngine* engine, const char* className)
	{
		engine->RegisterObjectMethod(className, "float get_length() const", JJ_METHODPR(Vector3f, Length, () const, float));
		engine->RegisterObjectMethod(className, "float get_lengthSquared() const", JJ_METHODPR(Vector3f, SqrLength, () const, float));
		engine->RegisterObjectMethod(className, "void normalize()", JJ_METHODPR(Vector3f, Normalize, (), Vector3f&));
		engine->RegisterObjectMethod(className, "vec3 normalized() const", JJ_METHODPR(Vector3f, Normalized, () const, Vector3f));
		engine->RegisterObjectMethod(className, "vec3 opMul(float) const", JJ_METHODPR(Vector3f, operator*, (float) const, Vector3f));
		engine->RegisterObjectMethod(className, "vec3 opMul(const vec3&in) const", JJ_METHODPR(Vector3f, operator*, (const Vector3f&) const, Vector3f));
		engine->RegisterObjectMethod(className, "vec3& opMulAssign(float)", JJ_METHODPR(Vector3f, operator*=, (float), Vector3f&));
		engine->RegisterObjectMethod(className, "vec3& opMulAssign(const vec3&in)", JJ_METHODPR(Vector3f, operator*=, (const Vector3f&), Vector3f&));
		engine->RegisterObjectMethod(className, "vec3 opAdd(const vec3&in) const", JJ_METHODPR(Vector3f, operator+, (const Vector3f&) const, Vector3f));
		engine->RegisterObjectMethod(className, "vec3& opAddAssign(const vec3&in)", JJ_METHODPR(Vector3f, operator+=, (const Vector3f&), Vector3f&));
		engine->RegisterObjectMethod(className, "vec3 opNeg() const", JJ_METHODPR(Vector3f, operator-, () const, Vector3f));
		engine->RegisterObjectMethod(className, "vec3 opSub(const vec3&in) const", JJ_METHODPR(Vector3f, operator-, (const Vector3f&) const, Vector3f));
		engine->RegisterObjectMethod(className, "vec3& opSubAssign(const vec3&in)", JJ_METHODPR(Vector3f, operator-=, (const Vector3f&), Vector3f&));
		engine->RegisterObjectMethod(className, "vec3 opDiv(float) const", JJ_METHODPR(Vector3f, operator/, (float) const, Vector3f));
		engine->RegisterObjectMethod(className, "vec3 opDiv(const vec3&in) const", JJ_METHODPR(Vector3f, operator/, (const Vector3f&) const, Vector3f));
		engine->RegisterObjectMethod(className, "vec3& opDivAssign(float)", JJ_METHODPR(Vector3f, operator/=, (float), Vector3f&));
		engine->RegisterObjectMethod(className, "vec3& opDivAssign(const vec3&in)", JJ_METHODPR(Vector3f, operator/=, (const Vector3f&), Vector3f&));
		engine->RegisterObjectMethod(className, "vec3& opAssign(const vec3&in)", JJ_METHODPR(Vector3f, operator=, (const Vector3f&), Vector3f&));
		engine->RegisterObjectMethod(className, "bool opEquals(const vec3&in) const", JJ_METHODPR(Vector3f, operator==, (const Vector3f&) const, bool));

		engine->RegisterObjectProperty(className, "float x", offsetof(Vector3f, X));
		engine->RegisterObjectProperty(className, "float y", offsetof(Vector3f, Y));
		engine->RegisterObjectProperty(className, "float z", offsetof(Vector3f, Z));
	}

	void RegisterMembers_Vector4f(asIScriptEngine* engine, const char* className)
	{
		engine->RegisterObjectMethod(className, "float get_length() const", JJ_METHODPR(Vector4f, Length, () const, float));
		engine->RegisterObjectMethod(className, "float get_lengthSquared() const", JJ_METHODPR(Vector4f, SqrLength, () const, float));
		engine->RegisterObjectMethod(className, "void normalize()", JJ_METHODPR(Vector4f, Normalize, (), Vector4f&));
		engine->RegisterObjectMethod(className, "vec4 normalized() const", JJ_METHODPR(Vector4f, Normalized, () const, Vector4f));
		engine->RegisterObjectMethod(className, "vec4 opMul(float) const", JJ_METHODPR(Vector4f, operator*, (float) const, Vector4f));
		engine->RegisterObjectMethod(className, "vec4 opMul(const vec4&in) const", JJ_METHODPR(Vector4f, operator*, (const Vector4f&) const, Vector4f));
		engine->RegisterObjectMethod(className, "vec4& opMulAssign(float)", JJ_METHODPR(Vector4f, operator*=, (float), Vector4f&));
		engine->RegisterObjectMethod(className, "vec4& opMulAssign(const vec4&in)", JJ_METHODPR(Vector4f, operator*=, (const Vector4f&), Vector4f&));
		engine->RegisterObjectMethod(className, "vec4 opAdd(const vec4&in) const", JJ_METHODPR(Vector4f, operator+, (const Vector4f&) const, Vector4f));
		engine->RegisterObjectMethod(className, "vec4& opAddAssign(const vec4&in)", JJ_METHODPR(Vector4f, operator+=, (const Vector4f&), Vector4f&));
		engine->RegisterObjectMethod(className, "vec4 opNeg() const", JJ_METHODPR(Vector4f, operator-, () const, Vector4f));
		engine->RegisterObjectMethod(className, "vec4 opSub(const vec4&in) const", JJ_METHODPR(Vector4f, operator-, (const Vector4f&) const, Vector4f));
		engine->RegisterObjectMethod(className, "vec4& opSubAssign(const vec4&in)", JJ_METHODPR(Vector4f, operator-=, (const Vector4f&), Vector4f&));
		engine->RegisterObjectMethod(className, "vec4 opDiv(float) const", JJ_METHODPR(Vector4f, operator/, (float) const, Vector4f));
		engine->RegisterObjectMethod(className, "vec4 opDiv(const vec4&in) const", JJ_METHODPR(Vector4f, operator/, (const Vector4f&) const, Vector4f));
		engine->RegisterObjectMethod(className, "vec4& opDivAssign(float)", JJ_METHODPR(Vector4f, operator/=, (float), Vector4f&));
		engine->RegisterObjectMethod(className, "vec4& opDivAssign(const vec4&in)", JJ_METHODPR(Vector4f, operator/=, (const Vector4f&), Vector4f&));
		engine->RegisterObjectMethod(className, "vec4& opAssign(const vec4&in)", JJ_METHODPR(Vector4f, operator=, (const Vector4f&), Vector4f&));
		engine->RegisterObjectMethod(className, "bool opEquals(const vec4&in) const", JJ_METHODPR(Vector4f, operator==, (const Vector4f&) const, bool));

		engine->RegisterObjectProperty(className, "float x", offsetof(Vector4f, X));
		engine->RegisterObjectProperty(className, "float y", offsetof(Vector4f, Y));
		engine->RegisterObjectProperty(className, "float z", offsetof(Vector4f, Z));
		engine->RegisterObjectProperty(className, "float w", offsetof(Vector4f, W));
	}

	void RegisterMembers_Color(asIScriptEngine* engine, const char* className)
	{
		engine->RegisterObjectMethod(className, "Color opMul(float) const", JJ_METHODPR(Colorf, operator*, (float) const, Colorf));
		engine->RegisterObjectMethod(className, "Color opMul(const Color&in) const", JJ_METHODPR(Colorf, operator*, (const Colorf&) const, Colorf));
		engine->RegisterObjectMethod(className, "Color& opMulAssign(float)", JJ_METHODPR(Colorf, operator*=, (float), Colorf&));
		engine->RegisterObjectMethod(className, "Color& opMulAssign(const Color&in)", JJ_METHODPR(Colorf, operator*=, (const Colorf&), Colorf&));
		engine->RegisterObjectMethod(className, "Color opAdd(const Color&in) const", JJ_METHODPR(Colorf, operator+, (const Colorf&) const, Colorf));
		engine->RegisterObjectMethod(className, "Color& opAddAssign(const Color&in)", JJ_METHODPR(Colorf, operator+=, (const Colorf&), Colorf&));
		engine->RegisterObjectMethod(className, "Color opSub(const Color&in) const", JJ_METHODPR(Colorf, operator-, (const Colorf&) const, Colorf));
		engine->RegisterObjectMethod(className, "Color& opSubAssign(const Color&in)", JJ_METHODPR(Colorf, operator-=, (const Colorf&), Colorf&));
		engine->RegisterObjectMethod(className, "Color& opAssign(const Color&in)", JJ_METHODPR(Colorf, operator=, (const Colorf&), Colorf&));
		engine->RegisterObjectMethod(className, "bool opEquals(const Color&in) const", JJ_METHODPR(Colorf, operator==, (const Colorf&) const, bool));

		engine->RegisterObjectProperty(className, "float r", offsetof(Colorf, R));
		engine->RegisterObjectProperty(className, "float g", offsetof(Colorf, G));
		engine->RegisterObjectProperty(className, "float b", offsetof(Colorf, B));
		engine->RegisterObjectProperty(className, "float a", offsetof(Colorf, A));
	}

	// (constructors as named functions: a lambda can't be a template argument before C++20, see ScriptGeneric.h)
	static void MathConstruct1(Vector2i* _ptr, const Vector2i& v) {
		new(_ptr) Vector2i(v.X, v.Y);
	}
	static void MathConstruct2(Vector2i* _ptr, std::int32_t x, std::int32_t y) {
		new(_ptr) Vector2i(x, y);
	}
	static void MathConstruct3(Vector3i* _ptr, const Vector3i& v) {
		new(_ptr) Vector3i(v.X, v.Y, v.Z);
	}
	static void MathConstruct4(Vector3i* _ptr, std::int32_t x, std::int32_t y, std::int32_t z) {
		new(_ptr) Vector3i(x, y, z);
	}
	static void MathConstruct5(Vector4i* _ptr, const Vector4i& v) {
		new(_ptr) Vector4i(v.X, v.Y, v.Z, v.W);
	}
	static void MathConstruct6(Vector4i* _ptr, std::int32_t x, std::int32_t y, std::int32_t z, std::int32_t w) {
		new(_ptr) Vector4i(x, y, z, w);
	}
	static void MathConstruct7(Vector2f* _ptr, const Vector2f& v) {
		new(_ptr) Vector2f(v);
	}
	static void MathConstruct8(Vector2f* _ptr, const Vector2i& v) {
		new(_ptr) Vector2f(v.X, v.Y);
	}
	static void MathConstruct9(Vector2f* _ptr, float x, float y) {
		new(_ptr) Vector2f(x, y);
	}
	static void MathConstruct10(Vector2f* _ptr, std::int32_t x, std::int32_t y) {
		new(_ptr) Vector2f(x, y);
	}
	static void MathConstruct11(Vector3f* _ptr, const Vector3f& v) {
		new(_ptr) Vector3f(v);
	}
	static void MathConstruct12(Vector3f* _ptr, const Vector3i& v) {
		new(_ptr) Vector3f(v.X, v.Y, v.Z);
	}
	static void MathConstruct13(Vector3f* _ptr, float x, float y, float z) {
		new(_ptr) Vector3f(x, y, z);
	}
	static void MathConstruct14(Vector3f* _ptr, std::int32_t x, std::int32_t y, std::int32_t z) {
		new(_ptr) Vector3f(x, y, z);
	}
	static void MathConstruct15(Vector4f* _ptr, const Vector4f& v) {
		new(_ptr) Vector4f(v);
	}
	static void MathConstruct16(Vector4f* _ptr, const Vector4i& v) {
		new(_ptr) Vector4f(v.X, v.Y, v.Z, v.W);
	}
	static void MathConstruct17(Vector4f* _ptr, float x, float y, float z, float w) {
		new(_ptr) Vector4f(x, y, z, w);
	}
	static void MathConstruct18(Vector4f* _ptr, std::int32_t x, std::int32_t y, std::int32_t z, std::int32_t w) {
		new(_ptr) Vector4f(x, y, z, w);
	}
	static void MathConstruct19(Vector4f* _ptr, const Colorf& v) {
		new(_ptr) Colorf(v);
	}
	static void MathConstruct20(Vector4f* _ptr, const Vector3f& v, float a) {
		new(_ptr) Colorf(v.X, v.Y, v.Z, a);
	}
	static void MathConstruct21(Vector4f* _ptr, const Vector4f& v) {
		new(_ptr) Colorf(v.X, v.Y, v.Z, v.W);
	}
	static void MathConstruct22(Vector4f* _ptr, float r, float g, float b) {
		new(_ptr) Colorf(r, g, b);
	}
	static void MathConstruct23(Vector4f* _ptr, float r, float g, float b, float a) {
		new(_ptr) Colorf(r, g, b, a);
	}

	void RegisterMath(asIScriptEngine* engine)
	{
		// Vectors (int)
		engine->RegisterObjectType("vec2i", sizeof(Vector2i), asOBJ_VALUE | asGetTypeTraits<Vector2i>() | asOBJ_POD | asOBJ_APP_CLASS_ALLINTS);
		engine->RegisterObjectBehaviour("vec2i", asBEHAVE_CONSTRUCT, "void f(const vec2i&in)", JJ_OBJFIRST(MathConstruct1));
		engine->RegisterObjectBehaviour("vec2i", asBEHAVE_CONSTRUCT, "void f(int, int)", JJ_OBJFIRST(MathConstruct2));
		RegisterMembers_Vector2i(engine, "vec2i");

		engine->RegisterObjectType("vec3i", sizeof(Vector3i), asOBJ_VALUE | asGetTypeTraits<Vector3i>() | asOBJ_POD | asOBJ_APP_CLASS_ALLINTS);
		engine->RegisterObjectBehaviour("vec3i", asBEHAVE_CONSTRUCT, "void f(const vec3i&in)", JJ_OBJFIRST(MathConstruct3));
		engine->RegisterObjectBehaviour("vec3i", asBEHAVE_CONSTRUCT, "void f(int, int, int)", JJ_OBJFIRST(MathConstruct4));
		RegisterMembers_Vector3i(engine, "vec3i");

		engine->RegisterObjectType("vec4i", sizeof(Vector4i), asOBJ_VALUE | asGetTypeTraits<Vector4i>() | asOBJ_POD | asOBJ_APP_CLASS_ALLINTS);
		engine->RegisterObjectBehaviour("vec4i", asBEHAVE_CONSTRUCT, "void f(const vec4i&in)", JJ_OBJFIRST(MathConstruct5));
		engine->RegisterObjectBehaviour("vec4i", asBEHAVE_CONSTRUCT, "void f(int, int, int, int)", JJ_OBJFIRST(MathConstruct6));
		RegisterMembers_Vector4i(engine, "vec4i");

		// Vectors (float)
		engine->RegisterObjectType("vec2", sizeof(Vector2f), asOBJ_VALUE | asGetTypeTraits<Vector2f>() | asOBJ_POD | asOBJ_APP_CLASS_ALLFLOATS);
		engine->RegisterObjectBehaviour("vec2", asBEHAVE_CONSTRUCT, "void f(const vec2&in)", JJ_OBJFIRST(MathConstruct7));
		engine->RegisterObjectBehaviour("vec2", asBEHAVE_CONSTRUCT, "void f(const vec2i&in)", JJ_OBJFIRST(MathConstruct8));
		engine->RegisterObjectBehaviour("vec2", asBEHAVE_CONSTRUCT, "void f(float, float)", JJ_OBJFIRST(MathConstruct9));
		engine->RegisterObjectBehaviour("vec2", asBEHAVE_CONSTRUCT, "void f(int, int)", JJ_OBJFIRST(MathConstruct10));
		RegisterMembers_Vector2f(engine, "vec2");

		engine->RegisterObjectType("vec3", sizeof(Vector3f), asOBJ_VALUE | asGetTypeTraits<Vector3f>() | asOBJ_POD | asOBJ_APP_CLASS_ALLFLOATS);
		engine->RegisterObjectBehaviour("vec3", asBEHAVE_CONSTRUCT, "void f(const vec3&in)", JJ_OBJFIRST(MathConstruct11));
		engine->RegisterObjectBehaviour("vec3", asBEHAVE_CONSTRUCT, "void f(const vec3i&in)", JJ_OBJFIRST(MathConstruct12));
		engine->RegisterObjectBehaviour("vec3", asBEHAVE_CONSTRUCT, "void f(float, float, float)", JJ_OBJFIRST(MathConstruct13));
		engine->RegisterObjectBehaviour("vec3", asBEHAVE_CONSTRUCT, "void f(int, int, int)", JJ_OBJFIRST(MathConstruct14));
		RegisterMembers_Vector2f(engine, "vec3");

		engine->RegisterObjectType("vec4", sizeof(Vector4f), asOBJ_VALUE | asGetTypeTraits<Vector4f>() | asOBJ_POD | asOBJ_APP_CLASS_ALLFLOATS);
		engine->RegisterObjectBehaviour("vec4", asBEHAVE_CONSTRUCT, "void f(const vec4&in)", JJ_OBJFIRST(MathConstruct15));
		engine->RegisterObjectBehaviour("vec4", asBEHAVE_CONSTRUCT, "void f(const vec4i&in)", JJ_OBJFIRST(MathConstruct16));
		engine->RegisterObjectBehaviour("vec4", asBEHAVE_CONSTRUCT, "void f(float, float, float, float)", JJ_OBJFIRST(MathConstruct17));
		engine->RegisterObjectBehaviour("vec4", asBEHAVE_CONSTRUCT, "void f(int, int, int, int)", JJ_OBJFIRST(MathConstruct18));
		RegisterMembers_Vector2f(engine, "vec4");

		// Color
		engine->RegisterObjectType("Color", sizeof(Colorf), asOBJ_VALUE | asGetTypeTraits<Colorf>() | asOBJ_POD | asOBJ_APP_CLASS_ALLFLOATS);
		engine->RegisterObjectBehaviour("Color", asBEHAVE_CONSTRUCT, "void f(const Color&in)", JJ_OBJFIRST(MathConstruct19));
		engine->RegisterObjectBehaviour("Color", asBEHAVE_CONSTRUCT, "void f(const vec3&in, float)", JJ_OBJFIRST(MathConstruct20));
		engine->RegisterObjectBehaviour("Color", asBEHAVE_CONSTRUCT, "void f(const vec4&in)", JJ_OBJFIRST(MathConstruct21));
		engine->RegisterObjectBehaviour("Color", asBEHAVE_CONSTRUCT, "void f(float, float, float)", JJ_OBJFIRST(MathConstruct22));
		engine->RegisterObjectBehaviour("Color", asBEHAVE_CONSTRUCT, "void f(float, float, float, float)", JJ_OBJFIRST(MathConstruct23));
		RegisterMembers_Color(engine, "Color");
	}
}

#endif