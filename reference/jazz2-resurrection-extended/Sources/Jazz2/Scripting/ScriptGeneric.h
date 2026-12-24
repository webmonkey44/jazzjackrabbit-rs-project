#pragma once

// Extended: the script bindings in AngelScript's portable ("generic") calling convention.
//
// AngelScript calls C++ functions natively only on the CPUs it has assembly for (x86, x64, ARM, ARM64, PPC,
// MIPS...). Elsewhere (s390x, RISC-V, LoongArch...) it builds with AS_MAX_PORTABILITY and refuses every native
// registration, so no level script could run there. These templates turn each bound C++ function into an
// asGENFUNC_t that reads its arguments from the script stack and writes its result back, so the same bindings
// work on every CPU. Which way is used is decided when the game is built (JAZZ2_SCRIPT_GENERIC, see
// cmake/FindAngelscript.cmake); the registrations use the JJ_* macros at the end of this file either way.
//
// How the generic interface stores things (as_generic.cpp): an argument's slot holds a primitive's value, an
// object's address (by value or handle) or a reference's address; a result goes to GetAddressOfReturnLocation():
// a primitive or an object by value is constructed there, a handle or a reference stores its address (as
// SetReturnAddress() does, without adding a reference: native functions hand out handles already counted).

#include <angelscript.h>

#include <cstdint>

#include <new>
#include <tuple>
#include <type_traits>
#include <utility>

namespace Jazz2::Scripting::Generic
{
	// A number in a slot, read as the script declared it (the C++ type may be wider or narrower: on a big-endian
	// CPU reading it as the C++ type would take the wrong bytes) and converted to the C++ type
	template<typename T>
	inline T ReadNumber(const void* p, int typeId) {
		using N = std::conditional_t<std::is_enum_v<T>, std::underlying_type<T>, std::common_type<T>>;
		using U = typename N::type;
		auto as = [](auto v) -> T {
			if constexpr (std::is_enum_v<T>) {
				return static_cast<T>(static_cast<U>(v));
			} else {
				return static_cast<T>(v);
			}
		};
		switch (typeId) {
			case asTYPEID_BOOL: return as(*static_cast<const bool*>(p));
			case asTYPEID_INT8: return as(*static_cast<const std::int8_t*>(p));
			case asTYPEID_UINT8: return as(*static_cast<const std::uint8_t*>(p));
			case asTYPEID_INT16: return as(*static_cast<const std::int16_t*>(p));
			case asTYPEID_UINT16: return as(*static_cast<const std::uint16_t*>(p));
			case asTYPEID_INT32: return as(*static_cast<const std::int32_t*>(p));
			case asTYPEID_UINT32: return as(*static_cast<const std::uint32_t*>(p));
			case asTYPEID_INT64: return as(*static_cast<const std::int64_t*>(p));
			case asTYPEID_UINT64: return as(*static_cast<const std::uint64_t*>(p));
			case asTYPEID_FLOAT: return as(*static_cast<const float*>(p));
			case asTYPEID_DOUBLE: return as(*static_cast<const double*>(p));
			default: return as(*static_cast<const std::int32_t*>(p));	// an enum: 32 bits
		}
	}

	// The address of an argument the C++ side takes as an object or a reference: the script declares it either as a
	// reference (the slot holds the address: GetArgAddress()) or as an object by value (the slot holds the address of
	// the script's copy: GetArgObject()). (GetAddressOfArg() already follows that address for objects by value, so it
	// can't be used for both.)
	inline void* ObjectArg(asIScriptGeneric* gen, asUINT i) {
		void* p = gen->GetArgAddress(i);
		return (p != nullptr ? p : gen->GetArgObject(i));
	}

	template<typename T>
	struct Arg
	{
		static T Get(asIScriptGeneric* gen, asUINT i) {
			if constexpr (std::is_class_v<T> || std::is_union_v<T>) {
				return *static_cast<T*>(ObjectArg(gen, i));	// an object by value (the script passes a copy's address)
			} else if constexpr (std::is_arithmetic_v<T> || std::is_enum_v<T>) {
				return ReadNumber<T>(gen->GetAddressOfArg(i), gen->GetArgTypeId(i));
			} else {
				return *reinterpret_cast<T*>(gen->GetAddressOfArg(i));	// a handle, or a pointer for a reference
			}
		}
	};
	template<typename T>
	struct Arg<T&>
	{
		static T& Get(asIScriptGeneric* gen, asUINT i) {
			return *static_cast<std::remove_cv_t<T>*>(ObjectArg(gen, i));
		}
	};

	template<typename R>
	inline void SetReturn(asIScriptGeneric* gen, R&& value) {
		using T = std::remove_cv_t<std::remove_reference_t<R>>;
		if constexpr (std::is_pointer_v<T>) {
			*reinterpret_cast<void**>(gen->GetAddressOfReturnLocation()) = (void*)value;
		} else if constexpr (std::is_arithmetic_v<T> || std::is_enum_v<T>) {
			// a number goes back as the script declared it (see ReadNumber())
			using N = std::conditional_t<std::is_enum_v<T>, std::underlying_type<T>, std::common_type<T>>;
			auto v = static_cast<typename N::type>(value);
			switch (gen->GetReturnTypeId()) {
				case asTYPEID_BOOL: gen->SetReturnByte(v ? 1 : 0); break;
				case asTYPEID_INT8: case asTYPEID_UINT8: gen->SetReturnByte((asBYTE)(std::int64_t)v); break;
				case asTYPEID_INT16: case asTYPEID_UINT16: gen->SetReturnWord((asWORD)(std::int64_t)v); break;
				case asTYPEID_INT64: case asTYPEID_UINT64: gen->SetReturnQWord((asQWORD)(std::int64_t)v); break;
				case asTYPEID_FLOAT: gen->SetReturnFloat((float)v); break;
				case asTYPEID_DOUBLE: gen->SetReturnDouble((double)v); break;
				default: gen->SetReturnDWord((asDWORD)(std::int64_t)v); break;	// 32 bits, or an enum
			}
		} else {
			new(gen->GetAddressOfReturnLocation()) T(std::forward<R>(value));
		}
	}

	template<typename R, typename F>
	inline void Invoke(asIScriptGeneric* gen, F&& call) {
		if constexpr (std::is_void_v<R>) {
			call();
		} else if constexpr (std::is_reference_v<R>) {
			R r = call();
			*reinterpret_cast<void**>(gen->GetAddressOfReturnLocation()) = (void*)&r;
		} else {
			SetReturn<R>(gen, call());
		}
	}

	// The object a method or OBJFIRST/OBJLAST function gets, as the parameter's type (pointer or reference)
	template<typename T>
	inline T Self(asIScriptGeneric* gen) {
		if constexpr (std::is_reference_v<T>) {
			return *static_cast<std::remove_reference_t<T>*>(gen->GetObject());
		} else {
			return static_cast<T>(gen->GetObject());
		}
	}

	// A plain function (asCALL_CDECL)
	template<auto F> struct FnImpl;
	template<typename R, typename... A, R (*F)(A...)>
	struct FnImpl<F>
	{
		template<std::size_t... I>
		static void Call(asIScriptGeneric* gen, std::index_sequence<I...>) {
			Invoke<R>(gen, [&]() -> R { return F(Arg<A>::Get(gen, (asUINT)I)...); });
		}
		static void Thunk(asIScriptGeneric* gen) {
			Call(gen, std::index_sequence_for<A...>{});
		}
	};

	// A method (asCALL_THISCALL)
	template<auto F> struct MethodImpl;
	template<typename C, typename R, typename... A, R (C::*F)(A...)>
	struct MethodImpl<F>
	{
		template<std::size_t... I>
		static void Call(asIScriptGeneric* gen, std::index_sequence<I...>) {
			C* self = static_cast<C*>(gen->GetObject());
			Invoke<R>(gen, [&]() -> R { return (self->*F)(Arg<A>::Get(gen, (asUINT)I)...); });
		}
		static void Thunk(asIScriptGeneric* gen) {
			Call(gen, std::index_sequence_for<A...>{});
		}
	};
	template<typename C, typename R, typename... A, R (C::*F)(A...) const>
	struct MethodImpl<F>
	{
		template<std::size_t... I>
		static void Call(asIScriptGeneric* gen, std::index_sequence<I...>) {
			const C* self = static_cast<const C*>(gen->GetObject());
			Invoke<R>(gen, [&]() -> R { return (self->*F)(Arg<A>::Get(gen, (asUINT)I)...); });
		}
		static void Thunk(asIScriptGeneric* gen) {
			Call(gen, std::index_sequence_for<A...>{});
		}
	};

	// A function that gets the object as its last parameter (asCALL_CDECL_OBJLAST)
	template<auto F> struct ObjLastImpl;
	template<typename R, typename... A, R (*F)(A...)>
	struct ObjLastImpl<F>
	{
		template<typename Obj, std::size_t... I>
		static void Call(asIScriptGeneric* gen, std::index_sequence<I...>) {
			using Args = std::tuple<A...>;
			Invoke<R>(gen, [&]() -> R {
				return F(Arg<std::tuple_element_t<I, Args>>::Get(gen, (asUINT)I)..., Self<Obj>(gen));
			});
		}
		static void Thunk(asIScriptGeneric* gen) {
			using Args = std::tuple<A...>;
			Call<std::tuple_element_t<sizeof...(A) - 1, Args>>(gen, std::make_index_sequence<sizeof...(A) - 1>{});
		}
	};

	// A function that gets the object as its first parameter (asCALL_CDECL_OBJFIRST)
	template<auto F> struct ObjFirstImpl;
	template<typename R, typename O, typename... A, R (*F)(O, A...)>
	struct ObjFirstImpl<F>
	{
		template<std::size_t... I>
		static void Call(asIScriptGeneric* gen, std::index_sequence<I...>) {
			Invoke<R>(gen, [&]() -> R { return F(Self<O>(gen), Arg<A>::Get(gen, (asUINT)I)...); });
		}
		static void Thunk(asIScriptGeneric* gen) {
			Call(gen, std::index_sequence_for<A...>{});
		}
	};
}

#if defined(JAZZ2_SCRIPT_GENERIC)
#	define JJ_FN(f)							asFUNCTION((::Jazz2::Scripting::Generic::FnImpl<f>::Thunk)), asCALL_GENERIC
#	define JJ_FNPR(f, p, r)					asFUNCTION((::Jazz2::Scripting::Generic::FnImpl<static_cast<r (*)p>(f)>::Thunk)), asCALL_GENERIC
#	define JJ_METHOD(c, m)					asFUNCTION((::Jazz2::Scripting::Generic::MethodImpl<&c::m>::Thunk)), asCALL_GENERIC
#	define JJ_METHODPR(c, m, p, r)			asFUNCTION((::Jazz2::Scripting::Generic::MethodImpl<static_cast<r (c::*)p>(&c::m)>::Thunk)), asCALL_GENERIC
#	define JJ_OBJLAST(f)					asFUNCTION((::Jazz2::Scripting::Generic::ObjLastImpl<f>::Thunk)), asCALL_GENERIC
#	define JJ_OBJLASTPR(f, p, r)			asFUNCTION((::Jazz2::Scripting::Generic::ObjLastImpl<static_cast<r (*)p>(f)>::Thunk)), asCALL_GENERIC
#	define JJ_OBJFIRST(f)					asFUNCTION((::Jazz2::Scripting::Generic::ObjFirstImpl<f>::Thunk)), asCALL_GENERIC
#	define JJ_OBJFIRSTPR(f, p, r)			asFUNCTION((::Jazz2::Scripting::Generic::ObjFirstImpl<static_cast<r (*)p>(f)>::Thunk)), asCALL_GENERIC
#else
#	define JJ_FN(f)							asFUNCTION(f), asCALL_CDECL
#	define JJ_FNPR(f, p, r)					asFUNCTIONPR(f, p, r), asCALL_CDECL
#	define JJ_METHOD(c, m)					asMETHOD(c, m), asCALL_THISCALL
#	define JJ_METHODPR(c, m, p, r)			asMETHODPR(c, m, p, r), asCALL_THISCALL
#	define JJ_OBJLAST(f)					asFUNCTION(f), asCALL_CDECL_OBJLAST
#	define JJ_OBJLASTPR(f, p, r)			asFUNCTIONPR(f, p, r), asCALL_CDECL_OBJLAST
#	define JJ_OBJFIRST(f)					asFUNCTION(f), asCALL_CDECL_OBJFIRST
#	define JJ_OBJFIRSTPR(f, p, r)			asFUNCTIONPR(f, p, r), asCALL_CDECL_OBJFIRST
#endif
