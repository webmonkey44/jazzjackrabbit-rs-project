#pragma once

#if defined(WITH_ANGELSCRIPT) || defined(DOXYGEN_GENERATING_OUTPUT)

#include <memory>
#include <vector>
#include <random>
#include "../../Main.h"
#include "../../nCine/Primitives/Rect.h"
#include "../../nCine/Base/Random.h"
#include "../Compatibility/JJ2Block.h"
#include "../Resources.h"
#include "RegisterArray.h"

#include <angelscript.h>
#include <cstdint>

#include <Containers/SmallVector.h>
#include <Containers/String.h>
#include <Containers/StringView.h>

using namespace Death::Containers;
using namespace nCine;

namespace Jazz2::Actors
{
	class Player;
}

namespace Jazz2::UI
{
	class HUD;
}

namespace Jazz2::Scripting
{
	class LevelScriptLoader;

	namespace Legacy
	{
		enum airjump {
			airjumpNONE = 0,
			airjumpHELICOPTER = 1,
			airjumpSPAZ = 2
		};

		enum ambientLighting {
			ambientLighting_OPTIONAL = 0,
			ambientLighting_BASIC = 1,
			ambientLighting_COMPLETE = 2
		};

		enum anim {
			mAMMO = 0,
			mBAT = 1,
			mBEEBOY = 2,
			mBEES = 3,
			mBIGBOX = 4,
			mBIGROCK = 5,
			mBIGTREE = 6,
			mBILSBOSS = 7,
			mBIRD = 8,
			mBIRD3D = 9,
			mBOLLPLAT = 10,
			mBONUS = 11,
			mBOSS = 12,
			mBRIDGE = 13,
			mBUBBA = 14,
			mBUMBEE = 15,
			mBUTTERFLY = 16,
			mCARROTPOLE = 17,
			mCAT = 18,
			mCAT2 = 19,
			mCATERPIL = 20,
			mCHUCK = 21,
			mCOMMON = 22,
			mCONTINUE = 23,
			mDEMON = 24,
			mDESTSCEN = 25,
			mDEVAN = 26,
			mDEVILDEVAN = 27,
			mDIAMPOLE = 28,
			mDOG = 29,
			mDOOR = 30,
			mDRAGFLY = 31,
			mDRAGON = 32,

			mEVA = 38,
			mFACES = 39,

			mFATCHK = 41,
			mFENCER = 42,
			mFISH = 43,
			mFLAG = 44,
			mFLARE = 45,
			mFONT = 46,
			mFROG = 47,
			mFRUITPLAT = 48,
			mGEMRING = 49,
			mGLOVE = 50,
			mGRASSPLAT = 51,
			mHATTER = 52,
			mHELMUT = 53,

			mJAZZ = 55,
			mJAZZ3D = 56,

			mJUNGLEPOLE = 58,
			mLABRAT = 59,
			mLIZARD = 60,
			mLORI = 61,
			mLORI2 = 62,

			mMENU = 64,
			mMENUFONT = 65,

			mMONKEY = 67,
			mMOTH = 68,

			mPICKUPS = 71,
			mPINBALL = 72,
			mPINKPLAT = 73,
			mPSYCHPOLE = 74,
			mQUEEN = 75,
			mRAPIER = 76,
			mRAVEN = 77,
			mROBOT = 78,
			mROCK = 79,
			mROCKTURT = 80,

			mSKELETON = 83,
			mSMALTREE = 84,
			mSNOW = 85,
			mSONCSHIP = 86,
			mSONICPLAT = 87,
			mSPARK = 88,
			mSPAZ = 89,
			mSPAZ2 = 90,
			mSPAZ3D = 91,
			mSPIKEBOLL = 93,
			mSPIKEBOLL3D = 94,
			mSPIKEPLAT = 95,
			mSPRING = 96,
			mSTEAM = 97,

			mSUCKER = 99,
			mTUBETURT = 100,
			mTUFBOSS = 101,
			mTUFTURT = 102,
			mTURTLE = 103,
			mTWEEDLE = 104,
			mUTERUS = 105,
			mVINE = 106,
			mWARP10 = 107,
			mWARP100 = 108,
			mWARP20 = 109,
			mWARP50 = 110,

			mWITCH = 112,
			mXBILSY = 113,
			mXLIZARD = 114,
			mXTURTLE = 115,
			mZDOG = 116,
			mZSPARK = 117,
			mZZAMMO = 128,
			mZZBETA = 129,
			mZZCOMMON = 130,
			mZZCONTINUE = 131,

			mZZFONT = 133,
			mZZMENUFONT = 135,
			mZZREPLACEMENTS = 137,
			mZZRETICLES = 138,
			mZZSCENERY = 139,
			mZZWARP = 141,

			mCOUNT = 142	// ANIM::CUSTOM[0]
		};

		enum dir {
			dirRIGHT = 0,
			dirLEFT = 1,
			dirUP = 2,
			dirCURRENT = 4
		};

		enum gameState {
			gameSTOPPED = 4,
			gameSTARTED = 0,
			gamePAUSED = 3,
			gamePREGAME = 1,
			gameOVERTIME = 2
		};

		enum gameConnection {
			gameLOCAL = 0,
			gameINTERNET = 1,
			gameLAN_TCP = 2
		};

		enum GM_ {
			GM_SP = 0,
			GM_COOP = 1,
			GM_BATTLE = 2,
			GM_CTF = 5,
			GM_TREASURE = 4,
			GM_RACE = 3
		};

		enum groundjump {
			groundjumpNONE = 0,
			groundjumpREGULARJUMP = 1,
			groundjumpJAZZ = 2,
			groundjumpSPAZ = 3,
			groundjumpLORI = 4
		};

		enum object {
			aUNKNOWN,

			aPLAYERBULLET1 = 1,
			aPLAYERBULLET2 = 2,
			aPLAYERBULLET3 = 3,
			aPLAYERBULLET4 = 4,
			aPLAYERBULLET5 = 5,
			aPLAYERBULLET6 = 6,
			aPLAYERBULLET8 = 7,
			aPLAYERBULLET9 = 8,
			aPLAYERBULLETP1 = 9,
			aPLAYERBULLETP2 = 10,
			aPLAYERBULLETP3 = 11,
			aPLAYERBULLETP4 = 12,
			aPLAYERBULLETP5 = 13,
			aPLAYERBULLETP6 = 14,
			aPLAYERBULLETP8 = 15,
			aPLAYERBULLETP9 = 16,
			aPLAYERBULLETC1 = 17,
			aPLAYERBULLETC2 = 18,
			aPLAYERBULLETC3 = 19,
			aBULLET = 20,
			aCATSMOKE = 21,
			aSHARD = 22,
			aEXPLOSION = 23,
			aBOUNCEONCE = 24,
			aREDGEMTEMP = 25,
			aPLAYERLASER = 26,
			aUTERUSEL = 27,
			aBIRD = 28,
			aBUBBLE = 29,
			aGUN3AMMO3 = 33,
			aGUN2AMMO3 = 34,
			aGUN4AMMO3 = 35,
			aGUN5AMMO3 = 36,
			aGUN6AMMO3 = 37,
			aGUN7AMMO3 = 38,
			aGUN8AMMO3 = 39,
			aGUN9AMMO3 = 40,
			aTURTLESHELL = 41,
			aSWINGVINE = 42,
			aBOMB = 43,
			aSILVERCOIN = 44,
			aGOLDCOIN = 45,
			aGUNCRATE = 46,
			aCARROTCRATE = 47,
			a1UPCRATE = 48,
			aGEMBARREL = 49,
			aCARROTBARREL = 50,
			a1UPBARREL = 51,
			aBOMBCRATE = 52,
			aGUN3AMMO15 = 53,
			aGUN2AMMO15 = 54,
			aGUN4AMMO15 = 55,
			aGUN5AMMO15 = 56,
			aGUN6AMMO15 = 57,
			aTNT = 58,
			aAIRBOARDGENERATOR = 59,
			aFROZENGREENSPRING = 60,
			aGUNFASTFIRE = 61,
			aSPRINGCRATE = 62,
			aREDGEM = 63,
			aGREENGEM = 64,
			aBLUEGEM = 65,
			aPURPLEGEM = 66,
			aSUPERREDGEM = 67,
			aBIRDCAGE = 68,
			aGUNBARREL = 69,
			aGEMCRATE = 70,
			aMORPHMONITOR = 71,
			aENERGYUP = 72,
			aFULLENERGY = 73,
			aFIRESHIELD = 74,
			aWATERSHIELD = 75,
			aLIGHTSHIELD = 76,
			aFASTFEET = 79,
			aEXTRALIFE = 80,
			aENDOFLEVELPOST = 81,
			aSAVEPOST = 83,
			aBONUSLEVELPOST = 84,
			aREDSPRING = 85,
			aGREENSPRING = 86,
			aBLUESPRING = 87,
			aINVINCIBILITY = 88,
			aEXTRATIME = 89,
			aFREEZER = 90,
			aHREDSPRING = 91,
			aHGREENSPRING = 92,
			aHBLUESPRING = 93,
			aBIRDMORPHMONITOR = 94,
			aTRIGGERCRATE = 95,
			aFLYCARROT = 96,
			aRECTREDGEM = 97,
			aRECTGREENGEM = 98,
			aRECTBLUEGEM = 99,
			aTUFTURT = 100,
			aTUFBOSS = 101,
			aLABRAT = 102,
			aDRAGON = 103,
			aLIZARD = 104,
			aBUMBEE = 105,
			aRAPIER = 106,
			aSPARK = 107,
			aBAT = 108,
			aSUCKER = 109,
			aCATERPILLAR = 110,
			aCHESHIRE1 = 111,
			aCHESHIRE2 = 112,
			aHATTER = 113,
			aBILSYBOSS = 114,
			aSKELETON = 115,
			aDOGGYDOGG = 116,
			aNORMTURTLE = 117,
			aHELMUT = 118,
			aDEMON = 120,
			aDRAGONFLY = 123,
			aMONKEY = 124,
			aFATCHK = 125,
			aFENCER = 126,
			aFISH = 127,
			aMOTH = 128,
			aSTEAM = 129,
			aROCK = 130,
			aGUN1POWER = 131,
			aGUN2POWER = 132,
			aGUN3POWER = 133,
			aGUN4POWER = 134,
			aGUN5POWER = 135,
			aGUN6POWER = 136,
			aPINLEFTPADDLE = 137,
			aPINRIGHTPADDLE = 138,
			aPIN500BUMP = 139,
			aPINCARROTBUMP = 140,
			aAPPLE = 141,
			aBANANA = 142,
			aCHERRY = 143,
			aORANGE = 144,
			aPEAR = 145,
			aPRETZEL = 146,
			aSTRAWBERRY = 147,
			aSTEADYLIGHT = 148,
			aPULZELIGHT = 149,
			aFLICKERLIGHT = 150,
			aQUEENBOSS = 151,
			aFLOATSUCKER = 152,
			aBRIDGE = 153,
			aLEMON = 154,
			aLIME = 155,
			aTHING = 156,
			aWMELON = 157,
			aPEACH = 158,
			aGRAPES = 159,
			aLETTUCE = 160,
			aEGGPLANT = 161,
			aCUCUMB = 162,
			aCOKE = 163,
			aPEPSI = 164,
			aMILK = 165,
			aPIE = 166,
			aCAKE = 167,
			aDONUT = 168,
			aCUPCAKE = 169,
			aCHIPS = 170,
			aCANDY1 = 171,
			aCHOCBAR = 172,
			aICECREAM = 173,
			aBURGER = 174,
			aPIZZA = 175,
			aFRIES = 176,
			aCHICKLEG = 177,
			aSANDWICH = 178,
			aTACOBELL = 179,
			aWEENIE = 180,
			aHAM = 181,
			aCHEESE = 182,
			aFLOATLIZARD = 183,
			aSTANDMONKEY = 184,
			aDESTRUCTSCENERY = 185,
			aDESTRUCTSCENERYBOMB = 186,
			aCOLLAPSESCENERY = 187,
			aSTOMPSCENERY = 188,
			aGEMSTOMP = 189,
			aRAVEN = 190,
			aTUBETURTLE = 191,
			aGEMRING = 192,
			aROTSMALLTREE = 193,
			aAMBIENTSOUND = 194,
			aUTERUS = 195,
			aCRAB = 196,
			aWITCH = 197,
			aROCKTURT = 198,
			aBUBBA = 199,
			aDEVILDEVAN = 200,
			aDEVANROBOT = 201,
			aROBOT = 202,
			aCARROTUSPOLE = 203,
			aPSYCHPOLE = 204,
			aDIAMONDUSPOLE = 205,
			aFRUITPLATFORM = 209,
			aBOLLPLATFORM = 210,
			aGRASSPLATFORM = 211,
			aPINKPLATFORM = 212,
			aSONICPLATFORM = 213,
			aSPIKEPLATFORM = 214,
			aSPIKEBOLL = 215,
			aGENERATOR = 216,
			aEVA = 217,
			aBUBBLER = 218,
			aTNTPOWER = 219,
			aGUN8POWER = 220,
			aGUN9POWER = 221,
			aSPIKEBOLL3D = 223,
			aSPRINGCORD = 224,
			aBEES = 225,
			aCOPTER = 226,
			aLASERSHIELD = 227,
			aSTOPWATCH = 228,
			aJUNGLEPOLE = 229,
			aBIGROCK = 231,
			aBIGBOX = 232,
			aTRIGGERSCENERY = 234,
			aSONICBOSS = 235,
			aBUTTERFLY = 236,
			aBEEBOY = 237,
			aSNOW = 238,
			aTWEEDLEBOSS = 241,
			aAIRBOARD = 243,
			aFLAG = 244,
			aXNORMTURTLE = 248,
			aXLIZARD = 249,
			aXFLOATLIZARD = 250,
			aXBILSYBOSS = 251,
			aZCAT = 252,
			aZGHOST = 253,

			areaONEWAY = 1,
			areaHURT = 2,
			areaVINE = 3,
			areaHOOK = 4,
			areaSLIDE = 5,
			areaHPOLE = 6,
			areaVPOLE = 7,
			areaFLYOFF = 8,
			areaRICOCHET = 9,
			areaBELTRIGHT = 10,
			areaBELTLEFT = 11,
			areaBELTACCRIGHT = 12,
			areaBELTACCLEFT = 13,
			areaSTOPENEMY = 14,
			areaWINDLEFT = 15,
			areaWINDRIGHT = 16,
			areaEOL = 17,
			areaWARPEOL = 18,
			areaENDMORPH = 19,
			areaFLOATUP = 20,
			areaROCKTRIGGER = 21,
			areaDIMLIGHT = 22,
			areaSETLIGHT = 23,
			areaLIMITXSCROLL = 24,
			areaRESETLIGHT = 25,
			areaWARPSECRET = 26,
			areaECHO = 27,
			areaBOSSTRIGGER = 28,
			areaJAZZLEVELSTART = 29,
			areaSPAZLEVELSTART = 30,
			areaMPLEVELSTART = 31,
			areaLORILEVELSTART = 32,
			areaWARP = 230,
			areaWARPTARGET = 240,
			areaAREAID = 242,
			areaNOFIREZONE = 245,
			areaTRIGGERZONE = 246,

			aSUCKERTUBE = 206,
			aTEXT = 207,
			aWATERLEVEL = 208,
			aMORPHFROG = 222,
			aWATERBLOCK = 233,

			aCOUNT
		};

		enum particle {
			particleNONE = 0,
			particlePIXEL = 1,
			particleFIRE = 2,
			particleSMOKE = 3,
			particleICETRAIL = 4,
			particleSPARK = 5,
			particleSCORE = 6,
			particleSNOW = 7,
			particleRAIN = 8,
			particleFLOWER = 9,
			particleLEAF = 10,
			particleSTAR = 11,
			particleTILE = 64
		};

		enum playerAnim {
			mJAZZ_AIRBOARD = 0,
			mJAZZ_AIRBOARDTURN = 1,
			mJAZZ_BUTTSTOMPLAND = 2,
			mJAZZ_CORPSE = 3,
			mJAZZ_DIE = 4,
			mJAZZ_DIVE = 5,
			mJAZZ_DIVEFIREQUIT = 6,
			mJAZZ_DIVEFIRERIGHT = 7,
			mJAZZ_DIVEUP = 8,
			mJAZZ_EARBRACHIATE = 9,
			mJAZZ_ENDOFLEVEL = 10,
			mJAZZ_FALL = 11,
			mJAZZ_FALLBUTTSTOMP = 12,
			mJAZZ_FALLLAND = 13,
			mJAZZ_FIRE = 14,
			mJAZZ_FIREUP = 15,
			mJAZZ_FIREUPQUIT = 16,
			mJAZZ_FROG = 17,
			mJAZZ_HANGFIREQUIT = 18,
			mJAZZ_HANGFIREREST = 19,
			mJAZZ_HANGFIREUP = 20,
			mJAZZ_HANGIDLE1 = 21,
			mJAZZ_HANGIDLE2 = 22,
			mJAZZ_HANGINGFIREQUIT = 23,
			mJAZZ_HANGINGFIRERIGHT = 24,
			mJAZZ_HELICOPTER = 25,
			mJAZZ_HELICOPTERFIREQUIT = 26,
			mJAZZ_HELICOPTERFIRERIGHT = 27,
			mJAZZ_HPOLE = 28,
			mJAZZ_HURT = 29,
			mJAZZ_IDLE1 = 30,
			mJAZZ_IDLE2 = 31,
			mJAZZ_IDLE3 = 32,
			mJAZZ_IDLE4 = 33,
			mJAZZ_IDLE5 = 34,
			mJAZZ_JUMPFIREQUIT = 35,
			mJAZZ_JUMPFIRERIGHT = 36,
			mJAZZ_JUMPING1 = 37,
			mJAZZ_JUMPING2 = 38,
			mJAZZ_JUMPING3 = 39,
			mJAZZ_LEDGEWIGGLE = 40,
			mJAZZ_LIFT = 41,
			mJAZZ_LIFTJUMP = 42,
			mJAZZ_LIFTLAND = 43,
			mJAZZ_LOOKUP = 44,
			mJAZZ_LOOPY = 45,
			mJAZZ_PUSH = 46,
			mJAZZ_QUIT = 47,
			mJAZZ_REV1 = 48,
			mJAZZ_REV2 = 49,
			mJAZZ_REV3 = 50,
			mJAZZ_RIGHTFALL = 51,
			mJAZZ_RIGHTJUMP = 52,
			mJAZZ_ROLLING = 53,
			mJAZZ_RUN1 = 54,
			mJAZZ_RUN2 = 55,
			mJAZZ_RUN3 = 56,
			mJAZZ_SKID1 = 57,
			mJAZZ_SKID2 = 58,
			mJAZZ_SKID3 = 59,
			mJAZZ_SPRING = 60,
			mJAZZ_STAND = 61,
			mJAZZ_STATIONARYJUMP = 62,
			mJAZZ_STATIONARYJUMPEND = 63,
			mJAZZ_STATIONARYJUMPSTART = 64,
			mJAZZ_STONED = 65,
			mJAZZ_SWIMDOWN = 66,
			mJAZZ_SWIMRIGHT = 67,
			mJAZZ_SWIMTURN1 = 68,
			mJAZZ_SWIMTURN2 = 69,
			mJAZZ_SWIMUP = 70,
			mJAZZ_SWINGINGVINE = 71,
			mJAZZ_TELEPORT = 72,
			mJAZZ_TELEPORTFALL = 73,
			mJAZZ_TELEPORTFALLING = 74,
			mJAZZ_TELEPORTFALLTELEPORT = 75,
			mJAZZ_TELEPORTSTAND = 76,
			mJAZZ_VPOLE = 77
		};

		enum spriteType {
			spriteType_NORMAL = 0,
			spriteType_TRANSLUCENT = 1,
			spriteType_TINTED = 2,
			spriteType_GEM = 5,
			spriteType_INVISIBLE = 10,
			spriteType_SINGLECOLOR = 11,
			spriteType_RESIZED = 12,
			spriteType_NEONGLOW = 15,
			spriteType_FROZEN = 16,
			spriteType_PLAYER = 17,
			spriteType_PALSHIFT = 18,
			spriteType_SHADOW = 20,
			spriteType_SINGLEHUE = 21,
			spriteType_BRIGHTNESS = 22,
			spriteType_TRANSLUCENTCOLOR = 23,
			spriteType_TRANSLUCENTPLAYER = 24,
			spriteType_TRANSLUCENTPALSHIFT = 25,
			spriteType_TRANSLUCENTSINGLEHUE = 26,
			spriteType_ALPHAMAP = 27,
			spriteType_MENUPLAYER = 28,
			spriteType_BLENDNORMAL = 29,
			spriteType_BLENDDARKEN = 30,
			spriteType_BLENDLIGHTEN = 31,
			spriteType_BLENDHUE = 32,
			spriteType_BLENDSATURATION = 33,
			spriteType_BLENDCOLOR = 34,
			spriteType_BLENDLUMINANCE = 35,
			spriteType_BLENDMULTIPLY = 36,
			spriteType_BLENDSCREEN = 37,
			spriteType_BLENDDISSOLVE = 38,
			spriteType_BLENDOVERLAY = 39,
			spriteType_BLENDHARDLIGHT = 40,
			spriteType_BLENDSOFTLIGHT = 41,
			spriteType_BLENDDIFFERENCE = 42,
			spriteType_BLENDDODGE = 43,
			spriteType_BLENDBURN = 44,
			spriteType_BLENDEXCLUSION = 45,
			spriteType_TRANSLUCENTTILE = 46,
			spriteType_CHROMAKEY = 47,
			spriteType_MAPPING = 48,
			spriteType_TRANSLUCENTMAPPING = 49
		};

		enum sound {
			sAMMO_BLUB1 = 0,
			sAMMO_BLUB2 = 1,
			sAMMO_BMP1 = 2,
			sAMMO_BMP2 = 3,
			sAMMO_BMP3 = 4,
			sAMMO_BMP4 = 5,
			sAMMO_BMP5 = 6,
			sAMMO_BMP6 = 7,
			sAMMO_BOEM1 = 8,
			sAMMO_BUL1 = 9,
			sAMMO_BULFL1 = 10,
			sAMMO_BULFL2 = 11,
			sAMMO_BULFL3 = 12,
			sAMMO_FIREGUN1A = 13,
			sAMMO_FIREGUN2A = 14,
			sAMMO_FUMP = 15,
			sAMMO_GUN1 = 16,
			sAMMO_GUN2 = 17,
			sAMMO_GUN3PLOP = 18,
			sAMMO_GUNFLP = 19,
			sAMMO_GUNFLP1 = 20,
			sAMMO_GUNFLP2 = 21,
			sAMMO_GUNFLP3 = 22,
			sAMMO_GUNFLP4 = 23,
			sAMMO_GUNFLPL = 24,
			sAMMO_GUNJAZZ = 25,
			sAMMO_GUNVELOCITY = 26,
			sAMMO_ICEGUN = 27,
			sAMMO_ICEGUN2 = 28,
			sAMMO_ICEGUNPU = 29,
			sAMMO_ICEPU1 = 30,
			sAMMO_ICEPU2 = 31,
			sAMMO_ICEPU3 = 32,
			sAMMO_ICEPU4 = 33,
			sAMMO_LASER = 34,
			sAMMO_LASER2 = 35,
			sAMMO_LASER3 = 36,
			sAMMO_LAZRAYS = 37,
			sAMMO_MISSILE = 38,
			sAMMO_SPZBL1 = 39,
			sAMMO_SPZBL2 = 40,
			sAMMO_SPZBL3 = 41,
			sBAT_BATFLY1 = 42,
			sBILSBOSS_BILLAPPEAR = 43,
			sBILSBOSS_FINGERSNAP = 44,
			sBILSBOSS_FIRE = 45,
			sBILSBOSS_FIRESTART = 46,
			sBILSBOSS_SCARY3 = 47,
			sBILSBOSS_THUNDER = 48,
			sBILSBOSS_ZIP = 49,
			sBONUS_BONUS1 = 50,
			sBONUS_BONUSBLUB = 51,
			sBUBBA_BUBBABOUNCE1 = 52,
			sBUBBA_BUBBABOUNCE2 = 53,
			sBUBBA_BUBBAEXPLO = 54,
			sBUBBA_FROG2 = 55,
			sBUBBA_FROG3 = 56,
			sBUBBA_FROG4 = 57,
			sBUBBA_FROG5 = 58,
			sBUBBA_SNEEZE2 = 59,
			sBUBBA_TORNADOATTACK2 = 60,
			sBUMBEE_BEELOOP = 61,
			sCATERPIL_RIDOE = 62,
			sCOMMON_AIRBOARD = 63,
			sCOMMON_AIRBTURN = 64,
			sCOMMON_AIRBTURN2 = 65,
			sCOMMON_BASE1 = 66,
			sCOMMON_BELL_FIRE = 67,
			sCOMMON_BELL_FIRE2 = 68,
			sCOMMON_BENZIN1 = 69,
			sCOMMON_BIRDFLY = 70,
			sCOMMON_BIRDFLY2 = 71,
			sCOMMON_BLOKPLOP = 72,
			sCOMMON_BLUB1 = 73,
			sCOMMON_BUBBLGN1 = 74,
			sCOMMON_BURN = 75,
			sCOMMON_BURNIN = 76,
			sCOMMON_CANSPS = 77,
			sCOMMON_CLOCK = 78,
			sCOMMON_COIN = 79,
			sCOMMON_COLLAPS = 80,
			sCOMMON_CUP = 81,
			sCOMMON_DAMPED1 = 82,
			sCOMMON_DOWN = 83,
			sCOMMON_DOWNFL2 = 84,
			sCOMMON_DRINKSPAZZ1 = 85,
			sCOMMON_DRINKSPAZZ2 = 86,
			sCOMMON_DRINKSPAZZ3 = 87,
			sCOMMON_DRINKSPAZZ4 = 88,
			sCOMMON_EAT1 = 89,
			sCOMMON_EAT2 = 90,
			sCOMMON_EAT3 = 91,
			sCOMMON_EAT4 = 92,
			sCOMMON_ELECTRIC1 = 93,
			sCOMMON_ELECTRIC2 = 94,
			sCOMMON_ELECTRICHIT = 95,
			sCOMMON_EXPL_TNT = 96,
			sCOMMON_EXPSM1 = 97,
			sCOMMON_FLAMER = 98,
			sCOMMON_FLAP = 99,
			sCOMMON_FOEW1 = 100,
			sCOMMON_FOEW2 = 101,
			sCOMMON_FOEW3 = 102,
			sCOMMON_FOEW4 = 103,
			sCOMMON_FOEW5 = 104,
			sCOMMON_GEMSMSH1 = 105,
			sCOMMON_GLASS2 = 106,
			sCOMMON_GUNSM1 = 107,
			sCOMMON_HARP1 = 108,
			sCOMMON_HEAD = 109,
			sCOMMON_HELI1 = 110,
			sCOMMON_HIBELL = 111,
			sCOMMON_HOLYFLUT = 112,
			sCOMMON_HORN1 = 113,
			sCOMMON_ICECRUSH = 114,
			sCOMMON_IMPACT1 = 115,
			sCOMMON_IMPACT2 = 116,
			sCOMMON_IMPACT3 = 117,
			sCOMMON_IMPACT4 = 118,
			sCOMMON_IMPACT5 = 119,
			sCOMMON_IMPACT6 = 120,
			sCOMMON_IMPACT7 = 121,
			sCOMMON_IMPACT8 = 122,
			sCOMMON_IMPACT9 = 123,
			sCOMMON_ITEMTRE = 124,
			sCOMMON_JUMP = 125,
			sCOMMON_JUMP2 = 126,
			sCOMMON_LAND = 127,
			sCOMMON_LAND1 = 128,
			sCOMMON_LAND2 = 129,
			sCOMMON_LANDCAN1 = 130,
			sCOMMON_LANDCAN2 = 131,
			sCOMMON_LANDPOP = 132,
			sCOMMON_LOADJAZZ = 133,
			sCOMMON_LOADSPAZ = 134,
			sCOMMON_METALHIT = 135,
			sCOMMON_MONITOR = 136,
			sCOMMON_NOCOIN = 137,
			sCOMMON_PICKUP1 = 138,
			sCOMMON_PICKUPW1 = 139,
			sCOMMON_PISTOL1 = 140,
			sCOMMON_PLOOP1 = 141,
			sCOMMON_PLOP1 = 142,
			sCOMMON_PLOP2 = 143,
			sCOMMON_PLOP3 = 144,
			sCOMMON_PLOP4 = 145,
			sCOMMON_PLOPKORK = 146,
			sCOMMON_PREEXPL1 = 147,
			sCOMMON_PREHELI = 148,
			sCOMMON_REVUP = 149,
			sCOMMON_RINGGUN = 150,
			sCOMMON_RINGGUN2 = 151,
			sCOMMON_SHIELD1 = 152,
			sCOMMON_SHIELD4 = 153,
			sCOMMON_SHIELD_ELEC = 154,
			sCOMMON_SHLDOF3 = 155,
			sCOMMON_SLIP = 156,
			sCOMMON_SMASH = 157,
			sCOMMON_SPLAT1 = 158,
			sCOMMON_SPLAT2 = 159,
			sCOMMON_SPLAT3 = 160,
			sCOMMON_SPLAT4 = 161,
			sCOMMON_SPLUT = 162,
			sCOMMON_SPRING1 = 163,
			sCOMMON_STEAM = 164,
			sCOMMON_STEP = 165,
			sCOMMON_STRETCH = 166,
			sCOMMON_SWISH1 = 167,
			sCOMMON_SWISH2 = 168,
			sCOMMON_SWISH3 = 169,
			sCOMMON_SWISH4 = 170,
			sCOMMON_SWISH5 = 171,
			sCOMMON_SWISH6 = 172,
			sCOMMON_SWISH7 = 173,
			sCOMMON_SWISH8 = 174,
			sCOMMON_TELPORT1 = 175,
			sCOMMON_TELPORT2 = 176,
			sCOMMON_UP = 177,
			sCOMMON_WATER = 178,
			sCOMMON_WOOD1 = 179,
			sDEMON_RUN = 180,
			sDEVILDEVAN_DRAGONFIRE = 181,
			sDEVILDEVAN_FLAP = 182,
			sDEVILDEVAN_FROG4 = 183,
			sDEVILDEVAN_JUMPUP = 184,
			sDEVILDEVAN_LAUGH = 185,
			sDEVILDEVAN_PHASER2 = 186,
			sDEVILDEVAN_STRECH2 = 187,
			sDEVILDEVAN_STRECHTAIL = 188,
			sDEVILDEVAN_STRETCH1 = 189,
			sDEVILDEVAN_STRETCH3 = 190,
			sDEVILDEVAN_VANISH1 = 191,
			sDEVILDEVAN_WHISTLEDESCENDING2 = 192,
			sDEVILDEVAN_WINGSOUT = 193,
			sDOG_AGRESSIV = 194,
			sDOG_SNIF1 = 195,
			sDOG_WAF1 = 196,
			sDOG_WAF2 = 197,
			sDOG_WAF3 = 198,
			sDRAGFLY_BEELOOP = 199,
			sENDING_OHTHANK = 200,
			sENDTUNEJAZZ_TUNE = 201,
			sENDTUNELORI_CAKE = 202,
			sENDTUNESPAZ_TUNE = 203,
			sEPICLOGO_EPIC1 = 204,
			sEPICLOGO_EPIC2 = 205,
			sEVA_KISS1 = 206,
			sEVA_KISS2 = 207,
			sEVA_KISS3 = 208,
			sEVA_KISS4 = 209,
			sFAN_FAN = 210,
			sFATCHK_HIT1 = 211,
			sFATCHK_HIT2 = 212,
			sFATCHK_HIT3 = 213,
			sFENCER_FENCE1 = 214,
			sFROG_FROG = 215,
			sFROG_FROG1 = 216,
			sFROG_FROG2 = 217,
			sFROG_FROG3 = 218,
			sFROG_FROG4 = 219,
			sFROG_FROG5 = 220,
			sFROG_JAZZ2FROG = 221,
			sFROG_TONG = 222,
			sGLOVE_HIT = 223,
			sHATTER_CUP = 224,
			sHATTER_HAT = 225,
			sHATTER_PTOEI = 226,
			sHATTER_SPLIN = 227,
			sHATTER_SPLOUT = 228,
			sINTRO_BLOW = 229,
			sINTRO_BOEM1 = 230,
			sINTRO_BOEM2 = 231,
			sINTRO_BRAKE = 232,
			sINTRO_END = 233,
			sINTRO_GRAB = 234,
			sINTRO_GREN1 = 235,
			sINTRO_GREN2 = 236,
			sINTRO_GREN3 = 237,
			sINTRO_GUNM0 = 238,
			sINTRO_GUNM1 = 239,
			sINTRO_GUNM2 = 240,
			sINTRO_HELI = 241,
			sINTRO_HITSPAZ = 242,
			sINTRO_HITTURT = 243,
			sINTRO_IFEEL = 244,
			sINTRO_INHALE = 245,
			sINTRO_INSECT = 246,
			sINTRO_KATROL = 247,
			sINTRO_LAND = 248,
			sINTRO_MONSTER = 249,
			sINTRO_MONSTER2 = 250,
			sINTRO_ROCK = 251,
			sINTRO_ROPE1 = 252,
			sINTRO_ROPE2 = 253,
			sINTRO_RUN = 254,
			sINTRO_SHOT1 = 255,
			sINTRO_SHOTGRN = 256,
			sINTRO_SKI = 257,
			sINTRO_STRING = 258,
			sINTRO_SWISH1 = 259,
			sINTRO_SWISH2 = 260,
			sINTRO_SWISH3 = 261,
			sINTRO_SWISH4 = 262,
			sINTRO_UHTURT = 263,
			sINTRO_UP1 = 264,
			sINTRO_UP2 = 265,
			sINTRO_WIND_01 = 266,
			sJAZZSOUNDS_BALANCE = 267,
			sJAZZSOUNDS_HEY1 = 268,
			sJAZZSOUNDS_HEY2 = 269,
			sJAZZSOUNDS_HEY3 = 270,
			sJAZZSOUNDS_HEY4 = 271,
			sJAZZSOUNDS_IDLE = 272,
			sJAZZSOUNDS_JAZZV1 = 273,
			sJAZZSOUNDS_JAZZV2 = 274,
			sJAZZSOUNDS_JAZZV3 = 275,
			sJAZZSOUNDS_JAZZV4 = 276,
			sJAZZSOUNDS_JUMMY = 277,
			sJAZZSOUNDS_PFOE = 278,
			sLABRAT_BITE = 279,
			sLABRAT_EYE2 = 280,
			sLABRAT_EYE3 = 281,
			sLABRAT_MOUSE1 = 282,
			sLABRAT_MOUSE2 = 283,
			sLABRAT_MOUSE3 = 284,
			sLIZARD_LIZ1 = 285,
			sLIZARD_LIZ2 = 286,
			sLIZARD_LIZ4 = 287,
			sLIZARD_LIZ6 = 288,
			sLORISOUNDS_DIE1 = 289,
			sLORISOUNDS_HURT0 = 290,
			sLORISOUNDS_HURT1 = 291,
			sLORISOUNDS_HURT2 = 292,
			sLORISOUNDS_HURT3 = 293,
			sLORISOUNDS_HURT4 = 294,
			sLORISOUNDS_HURT5 = 295,
			sLORISOUNDS_HURT6 = 296,
			sLORISOUNDS_HURT7 = 297,
			sLORISOUNDS_LORI1 = 298,
			sLORISOUNDS_LORI2 = 299,
			sLORISOUNDS_LORIBOOM = 300,
			sLORISOUNDS_LORIFALL = 301,
			sLORISOUNDS_LORIJUMP = 302,
			sLORISOUNDS_LORIJUMP2 = 303,
			sLORISOUNDS_LORIJUMP3 = 304,
			sLORISOUNDS_LORIJUMP4 = 305,
			sLORISOUNDS_TOUCH = 306,
			sLORISOUNDS_WEHOO = 307,
			sMENUSOUNDS_SELECT0 = 308,
			sMENUSOUNDS_SELECT1 = 309,
			sMENUSOUNDS_SELECT2 = 310,
			sMENUSOUNDS_SELECT3 = 311,
			sMENUSOUNDS_SELECT4 = 312,
			sMENUSOUNDS_SELECT5 = 313,
			sMENUSOUNDS_SELECT6 = 314,
			sMENUSOUNDS_TYPE = 315,
			sMENUSOUNDS_TYPEENTER = 316,
			sMONKEY_SPLUT = 317,
			sMONKEY_THROW = 318,
			sMOTH_FLAPMOTH = 319,
			sORANGE_BOEML = 320,
			sORANGE_BOEMR = 321,
			sORANGE_BUBBELSL = 322,
			sORANGE_BUBBELSR = 323,
			sORANGE_GLAS1L = 324,
			sORANGE_GLAS1R = 325,
			sORANGE_GLAS2L = 326,
			sORANGE_GLAS2R = 327,
			sORANGE_MERGE = 328,
			sORANGE_SWEEP0L = 329,
			sORANGE_SWEEP0R = 330,
			sORANGE_SWEEP1L = 331,
			sORANGE_SWEEP1R = 332,
			sORANGE_SWEEP2L = 333,
			sORANGE_SWEEP2R = 334,
			sP2_CRUNCH = 335,
			sP2_FART = 336,
			sP2_FOEW1 = 337,
			sP2_FOEW4 = 338,
			sP2_FOEW5 = 339,
			sP2_FROG1 = 340,
			sP2_FROG2 = 341,
			sP2_FROG3 = 342,
			sP2_FROG4 = 343,
			sP2_FROG5 = 344,
			sP2_KISS4 = 345,
			sP2_OPEN = 346,
			sP2_PINCH1 = 347,
			sP2_PINCH2 = 348,
			sP2_PLOPSEQ1 = 349,
			sP2_PLOPSEQ2 = 350,
			sP2_PLOPSEQ3 = 351,
			sP2_PLOPSEQ4 = 352,
			sP2_POEP = 353,
			sP2_PTOEI = 354,
			sP2_SPLOUT = 355,
			sP2_SPLUT = 356,
			sP2_THROW = 357,
			sP2_TONG = 358,
			sPICKUPS_BOING_CHECK = 359,
			sPICKUPS_HELI2 = 360,
			sPICKUPS_STRETCH1A = 361,
			sPINBALL_BELL = 362,
			sPINBALL_FLIP1 = 363,
			sPINBALL_FLIP2 = 364,
			sPINBALL_FLIP3 = 365,
			sPINBALL_FLIP4 = 366,
			sQUEEN_LADYUP = 367,
			sQUEEN_SCREAM = 368,
			sRAPIER_GOSTDIE = 369,
			sRAPIER_GOSTLOOP = 370,
			sRAPIER_GOSTOOOH = 371,
			sRAPIER_GOSTRIP = 372,
			sRAPIER_HITCHAR = 373,
			sROBOT_BIG1 = 374,
			sROBOT_BIG2 = 375,
			sROBOT_CAN1 = 376,
			sROBOT_CAN2 = 377,
			sROBOT_HYDRO = 378,
			sROBOT_HYDRO2 = 379,
			sROBOT_HYDROFIL = 380,
			sROBOT_HYDROPUF = 381,
			sROBOT_IDLE1 = 382,
			sROBOT_IDLE2 = 383,
			sROBOT_JMPCAN1 = 384,
			sROBOT_JMPCAN10 = 385,
			sROBOT_JMPCAN2 = 386,
			sROBOT_JMPCAN3 = 387,
			sROBOT_JMPCAN4 = 388,
			sROBOT_JMPCAN5 = 389,
			sROBOT_JMPCAN6 = 390,
			sROBOT_JMPCAN7 = 391,
			sROBOT_JMPCAN8 = 392,
			sROBOT_JMPCAN9 = 393,
			sROBOT_METAL1 = 394,
			sROBOT_METAL2 = 395,
			sROBOT_METAL3 = 396,
			sROBOT_METAL4 = 397,
			sROBOT_METAL5 = 398,
			sROBOT_OPEN = 399,
			sROBOT_OUT = 400,
			sROBOT_POEP = 401,
			sROBOT_POLE = 402,
			sROBOT_SHOOT = 403,
			sROBOT_STEP1 = 404,
			sROBOT_STEP2 = 405,
			sROBOT_STEP3 = 406,
			sROCK_ROCK1 = 407,
			sRUSH_RUSH = 408,
			sSCIENCE_PLOPKAOS = 409,
			sSKELETON_BONE1 = 410,
			sSKELETON_BONE2 = 411,
			sSKELETON_BONE3 = 412,
			sSKELETON_BONE5 = 413,
			sSKELETON_BONE6 = 414,
			sSKELETON_BONE7 = 415,
			sSMALTREE_FALL = 416,
			sSMALTREE_GROUND = 417,
			sSMALTREE_HEAD = 418,
			sSONCSHIP_METAL1 = 419,
			sSONCSHIP_MISSILE2 = 420,
			sSONCSHIP_SCRAPE = 421,
			sSONCSHIP_SHIPLOOP = 422,
			sSONCSHIP_TARGETLOCK = 423,
			sSPAZSOUNDS_AUTSCH1 = 424,
			sSPAZSOUNDS_AUTSCH2 = 425,
			sSPAZSOUNDS_BIRDSIT = 426,
			sSPAZSOUNDS_BURP = 427,
			sSPAZSOUNDS_CHIRP = 428,
			sSPAZSOUNDS_EATBIRD = 429,
			sSPAZSOUNDS_HAHAHA = 430,
			sSPAZSOUNDS_HAHAHA2 = 431,
			sSPAZSOUNDS_HAPPY = 432,
			sSPAZSOUNDS_HIHI = 433,
			sSPAZSOUNDS_HOHOHO1 = 434,
			sSPAZSOUNDS_HOOO = 435,
			sSPAZSOUNDS_KARATE7 = 436,
			sSPAZSOUNDS_KARATE8 = 437,
			sSPAZSOUNDS_OHOH = 438,
			sSPAZSOUNDS_OOOH = 439,
			sSPAZSOUNDS_WOOHOO = 440,
			sSPAZSOUNDS_YAHOO = 441,
			sSPAZSOUNDS_YAHOO2 = 442,
			sSPRING_BOING_DOWN = 443,
			sSPRING_SPRING1 = 444,
			sSTEAM_STEAM = 445,
			sSTONED_STONED = 446,
			sSUCKER_FART = 447,
			sSUCKER_PINCH1 = 448,
			sSUCKER_PINCH2 = 449,
			sSUCKER_PINCH3 = 450,
			sSUCKER_PLOPSEQ1 = 451,
			sSUCKER_PLOPSEQ2 = 452,
			sSUCKER_PLOPSEQ3 = 453,
			sSUCKER_PLOPSEQ4 = 454,
			sSUCKER_UP = 455,
			sTUFBOSS_CATCH = 456,
			sTUFBOSS_RELEASE = 457,
			sTUFBOSS_SWING = 458,
			sTURTLE_BITE3 = 459,
			sTURTLE_HIDE = 460,
			sTURTLE_HITSHELL = 461,
			sTURTLE_IDLE1 = 462,
			sTURTLE_IDLE2 = 463,
			sTURTLE_NECK = 464,
			sTURTLE_SPK1TURT = 465,
			sTURTLE_SPK2TURT = 466,
			sTURTLE_SPK3TURT = 467,
			sTURTLE_SPK4TURT = 468,
			sTURTLE_TURN = 469,
			sUTERUS_CRABCLOSE = 470,
			sUTERUS_CRABOPEN2 = 471,
			sUTERUS_SCISSORS1 = 472,
			sUTERUS_SCISSORS2 = 473,
			sUTERUS_SCISSORS3 = 474,
			sUTERUS_SCISSORS4 = 475,
			sUTERUS_SCISSORS5 = 476,
			sUTERUS_SCISSORS6 = 477,
			sUTERUS_SCISSORS7 = 478,
			sUTERUS_SCISSORS8 = 479,
			sUTERUS_SCREAM1 = 480,
			sUTERUS_STEP1 = 481,
			sUTERUS_STEP2 = 482,
			sWIND_WIND2A = 483,
			sWITCH_LAUGH = 484,
			sWITCH_MAGIC = 485,
			sXBILSY_BILLAPPEAR = 486,
			sXBILSY_FINGERSNAP = 487,
			sXBILSY_FIRE = 488,
			sXBILSY_FIRESTART = 489,
			sXBILSY_SCARY3 = 490,
			sXBILSY_THUNDER = 491,
			sXBILSY_ZIP = 492,
			sXLIZARD_LIZ1 = 493,
			sXLIZARD_LIZ2 = 494,
			sXLIZARD_LIZ4 = 495,
			sXLIZARD_LIZ6 = 496,
			sXTURTLE_BITE3 = 497,
			sXTURTLE_HIDE = 498,
			sXTURTLE_HITSHELL = 499,
			sXTURTLE_IDLE1 = 500,
			sXTURTLE_IDLE2 = 501,
			sXTURTLE_NECK = 502,
			sXTURTLE_SPK1TURT = 503,
			sXTURTLE_SPK2TURT = 504,
			sXTURTLE_SPK3TURT = 505,
			sXTURTLE_SPK4TURT = 506,
			sXTURTLE_TURN = 507,
			sZDOG_AGRESSIV = 508,
			sZDOG_SNIF1 = 509,
			sZDOG_WAF1 = 510,
			sZDOG_WAF2 = 511,
			sZDOG_WAF3 = 512
		};

		enum state {
			sSTART = 0,
			sSLEEP = 1,
			sWAKE = 2,
			sKILL = 3,
			sDEACTIVATE = 4,
			sWALK = 5,
			sJUMP = 6,
			sFIRE = 7,
			sFLY = 8,
			sBOUNCE = 9,
			sEXPLODE = 10,
			sROCKETFLY = 11,
			sSTILL = 12,
			sFLOAT = 13,
			sHIT = 14,
			sSPRING = 15,
			sACTION = 16,
			sDONE = 17,
			sPUSH = 18,
			sFALL = 19,
			sFLOATFALL = 20,
			sCIRCLE = 21,
			sATTACK = 22,
			sFREEZE = 23,
			sFADEIN = 24,
			sFADEOUT = 25,
			sHIDE = 26,
			sTURN = 27,
			sIDLE = 28,
			sEXTRA = 29,
			sSTOP = 30,
			sWAIT = 31,
			sLAND = 32,
			sDELAYEDSTART = 33,
			sROTATE = 34,
			sDUCK = 35
		};

		enum tbgMode {
			tbgModeWARPHORIZON = 0,
			tbgModeTUNNEL = 1,
			tbgModeMENU = 2,
			tbgModeTILEMENU = 3,
			tbgModeWAVE = 4,
			tbgModeCYLINDER = 5,
			tbgModeREFLECTION = 6
		};


		/** @brief Describes how text is rendered (spacing, animation and special-character handling) */
		struct jjTEXTAPPEARANCE {
			enum align_ {
				align_DEFAULT,
				align_LEFT,
				align_CENTER,
				align_RIGHT
			};

			enum ch_ {
				ch_HIDE,
				ch_DISPLAY,
				ch_SPECIAL
			};

			/** @brief Horizontal wave amplitude */
			std::int32_t xAmp = 0;
			/** @brief Vertical wave amplitude */
			std::int32_t yAmp = 0;
			/** @brief Extra spacing between characters */
			std::int32_t spacing = 1;
			/** @brief Whether characters use fixed (monospace) width */
			bool monospace = false;
			/** @brief Whether a leading hash character is skipped */
			bool skipInitialHash = false;

			/** @brief How the at (@) character is handled */
			ch_ at = ch_DISPLAY;
			/** @brief How the caret (^) character is handled */
			ch_ caret = ch_DISPLAY;
			/** @brief How the hash (#) character is handled */
			ch_ hash = ch_DISPLAY;
			/** @brief How the newline character is handled */
			ch_ newline = ch_DISPLAY;
			/** @brief How the pipe (|) character is handled */
			ch_ pipe = ch_DISPLAY;
			/** @brief How the section (§) character is handled */
			ch_ section = ch_DISPLAY;
			/** @brief How the tilde (~) character is handled */
			ch_ tilde = ch_DISPLAY;
			/** @brief Horizontal text alignment */
			align_ align = align_DEFAULT;
			/** @brief What `\1` to `\9` do: shown as they are, change the color, or (dark text) take 2 pixels (not a property, only the mode sets it) */
			std::uint8_t escapes = 0;

			/** @brief Constructs a default appearance in place */
			static void constructor(void* self);
			/** @brief Constructs an appearance from a packed mode value */
			static void constructorMode(std::uint32_t mode, void* self);

			jjTEXTAPPEARANCE& operator=(std::uint32_t other);
		};

		/** @brief A single RGB palette color */
		struct jjPALCOLOR {
			/** @brief Red component */
			std::uint8_t red;
			/** @brief Green component */
			std::uint8_t green;
			/** @brief Blue component */
			std::uint8_t blue;

			/** @brief Constructs a black color in place */
			static void Create(void* self);
			/** @brief Constructs a color from red, green and blue components in place */
			static void CreateFromRgb(std::uint8_t red, std::uint8_t green, std::uint8_t blue, void* self);

			/** @brief Returns the hue component of the color */
			std::uint8_t getHue();
			/** @brief Returns the saturation component of the color */
			std::uint8_t getSat();
			/** @brief Returns the lightness component of the color */
			std::uint8_t getLight();

			/** @brief Reorders the color channels by the given source channels */
			void swizzle(std::uint32_t redc, std::uint32_t greenc, std::uint32_t bluec);
			/** @brief Sets the color from hue, saturation and lightness */
			void setHSL(std::int32_t hue, std::uint8_t sat, std::uint8_t light);

			jjPALCOLOR& operator=(const jjPALCOLOR& other);
			bool operator==(const jjPALCOLOR& other);
		};

		class jjPIXELMAP;
		/**
		 * @brief A 256-color palette
		 *
		 * Reference-counted wrapper around 256 @ref jjPALCOLOR entries, mirroring the original JJ2+ palette object.
		 * Scripts use it to read and edit individual colors and to fill, tint, gradient or copy ranges, then `apply()`
		 * the result to the screen (or `reset()` back to the level default). Backs the global `jjPalette`.
		 */
		class jjPAL
		{
		public:
			/** @brief Creates a new instance */
			jjPAL();
			~jjPAL();

			/** @brief Returns a new instance */
			static jjPAL* Create();

			/** @brief Increments the reference count */
			void AddRef();

			/** @brief Decrements the reference count */
			void Release();

			jjPAL& operator=(const jjPAL& o);

			bool operator==(const jjPAL& o);

			/** @brief Returns the color at the specified palette index */
			jjPALCOLOR& getColor(std::uint8_t idx);
			/** @brief Returns the read-only color at the specified palette index */
			const jjPALCOLOR& getConstColor(std::uint8_t idx) const;
			/** @brief Sets the color at the specified palette index */
			jjPALCOLOR& setColorEntry(std::uint8_t idx, jjPALCOLOR& value);

			/** @brief Resets the palette to the level default */
			void reset();
			/** @brief Applies the palette so it takes effect on screen */
			void apply();
			/** @brief Loads the palette from a file */
			bool load(const String& filename);
			/** @brief Fills the whole palette with the given color, blended by opacity */
			void fill(std::uint8_t red, std::uint8_t green, std::uint8_t blue, float opacity);
			/** @brief Tints a range of palette entries with the given color */
			void fillTint(std::uint8_t red, std::uint8_t green, std::uint8_t blue, std::uint8_t start, std::uint8_t length, float opacity);
			/** @brief Fills the whole palette with the given color, blended by opacity */
			void fillFromColor(jjPALCOLOR color, float opacity);
			/** @brief Tints a range of palette entries with the given color */
			void fillTintFromColor(jjPALCOLOR color, std::uint8_t start, std::uint8_t length, float opacity);
			/** @brief Writes a color gradient into a range of palette entries */
			void gradient(std::uint8_t red1, std::uint8_t green1, std::uint8_t blue1, std::uint8_t red2, std::uint8_t green2, std::uint8_t blue2, std::uint8_t start, std::uint8_t length, float opacity, bool inclusive);
			/** @brief Writes a color gradient into a range of palette entries */
			void gradientFromColor(jjPALCOLOR color1, jjPALCOLOR color2, std::uint8_t start, std::uint8_t length, float opacity, bool inclusive);
			/** @brief Copies a range of entries from another palette, blended by opacity */
			void copyFrom(std::uint8_t start, std::uint8_t length, std::uint8_t start2, const jjPAL& source, float opacity);
			/** @brief Returns the palette index closest to the given color */
			std::uint8_t findNearestColor(jjPALCOLOR color);

		private:
			std::int32_t _refCount;
			jjPALCOLOR _palette[256];
		};

		/**
		 * @brief A binary data stream for serialization and file I/O
		 *
		 * Reference-counted growable byte buffer that scripts use to serialize values. Typed `push`/`pop` and `get`
		 * helpers append and consume primitives and strings from either end, and the whole stream can be saved to or
		 * loaded from a file. Also used as the payload of networking packets sent via `jjSendPacket`.
		 */
		class jjSTREAM
		{
		public:
			/** @brief Creates a new instance */
			jjSTREAM();
			~jjSTREAM();

			/** @brief Returns a new empty instance */
			static jjSTREAM* Create();
			/** @brief Returns a new instance populated from a file */
			static jjSTREAM* CreateFromFile(const String& filename);

			/** @brief Increments the reference count */
			void AddRef();
			/** @brief Decrements the reference count */
			void Release();

			jjSTREAM& operator=(const jjSTREAM& o);

			/** @brief Replaces the contents (Extended) */
			void SetData(ArrayView<const std::uint8_t> data) {
				_data.assign(data.begin(), data.end());
			}

			/** @brief Returns the contents that were not read yet (Extended) */
			ArrayView<const std::uint8_t> GetData() const;

			/** @brief Returns the size of the stream in bytes */
			std::uint32_t getSize() const;
			/** @brief Returns whether the stream contains no data */
			bool isEmpty() const;
			/** @brief Saves the stream contents to a file */
			bool save(const String& tilename) const;
			/** @brief Removes all data from the stream */
			void clear();
			/** @brief Discards the given number of bytes from the front of the stream */
			bool discard(std::uint32_t count);

			/** @brief Appends the raw bytes of a string to the stream */
			bool write(const String& value);
			/** @brief Appends the contents of another stream */
			bool write(const jjSTREAM& value);
			/** @brief Reads the given number of bytes from the front into a string */
			bool get(String& value, std::uint32_t count);
			/** @brief Reads the given number of bytes from the front into another stream */
			bool get(jjSTREAM& value, std::uint32_t count);
			/** @brief Reads bytes from the front up to a delimiter into a string */
			bool getLine(String& value, const String& delim);

			/** @brief Appends a boolean value to the stream */
			bool push(bool value);
			/** @brief Appends an unsigned 8-bit value to the stream */
			bool push(std::uint8_t value);
			/** @brief Appends a signed 8-bit value to the stream */
			bool push(std::int8_t value);
			/** @brief Appends an unsigned 16-bit value to the stream */
			bool push(std::uint16_t value);
			/** @brief Appends a signed 16-bit value to the stream */
			bool push(std::int16_t value);
			/** @brief Appends an unsigned 32-bit value to the stream */
			bool push(std::uint32_t value);
			/** @brief Appends a signed 32-bit value to the stream */
			bool push(std::int32_t value);
			/** @brief Appends an unsigned 64-bit value to the stream */
			bool push(std::uint64_t value);
			/** @brief Appends a signed 64-bit value to the stream */
			bool push(std::int64_t value);
			/** @brief Appends a single-precision float to the stream */
			bool push(float value);
			/** @brief Appends a double-precision float to the stream */
			bool push(double value);
			/** @brief Appends a length-prefixed string to the stream */
			bool push(const String& value);
			/** @brief Appends the contents of another stream */
			bool push(const jjSTREAM& value);

			/** @brief Reads a boolean value from the front of the stream */
			bool pop(bool& value);
			/** @brief Reads an unsigned 8-bit value from the front of the stream */
			bool pop(std::uint8_t& value);
			/** @brief Reads a signed 8-bit value from the front of the stream */
			bool pop(std::int8_t& value);
			/** @brief Reads an unsigned 16-bit value from the front of the stream */
			bool pop(std::uint16_t& value);
			/** @brief Reads a signed 16-bit value from the front of the stream */
			bool pop(std::int16_t& value);
			/** @brief Reads an unsigned 32-bit value from the front of the stream */
			bool pop(std::uint32_t& value);
			/** @brief Reads a signed 32-bit value from the front of the stream */
			bool pop(std::int32_t& value);
			/** @brief Reads an unsigned 64-bit value from the front of the stream */
			bool pop(std::uint64_t& value);
			/** @brief Reads a signed 64-bit value from the front of the stream */
			bool pop(std::int64_t& value);
			/** @brief Reads a single-precision float from the front of the stream */
			bool pop(float& value);
			/** @brief Reads a double-precision float from the front of the stream */
			bool pop(double& value);
			/** @brief Reads a length-prefixed string from the front of the stream */
			bool pop(String& value);
			/** @brief Reads stream contents from the front into another stream */
			bool pop(jjSTREAM& value);

		private:
			std::int32_t _refCount;
			SmallVector<std::uint8_t, 0> _data;
			// Reads advance this instead of erasing from the front, so reading a large stream stays linear
			std::uint32_t _readPos;

			const std::uint8_t* PeekFront(std::uint32_t count) const;
			bool Take(void* target, std::uint32_t count);
			void Append(const void* source, std::uint32_t count);

			template<class T>
			bool PushValue(const T& value) {
				Append(&value, sizeof(T));
				return true;
			}

			template<class T>
			bool PopValue(T& value) {
				return Take(&value, sizeof(T));
			}
		};

		/** @brief A seedable pseudo-random number generator */
		class jjRNG
		{
		public:
			/** @brief Creates a new instance seeded with the given value */
			jjRNG(std::uint64_t seed);
			~jjRNG();

			/** @brief Returns a new instance seeded with the given value */
			static jjRNG* Create(std::uint64_t seed);

			/** @brief Increments the reference count */
			void AddRef();
			/** @brief Decrements the reference count */
			void Release();

			std::uint64_t operator()();

			jjRNG& operator=(const jjRNG& o);

			bool operator==(const jjRNG& o) const;

			/** @brief Reseeds the generator with the given value */
			void seed(std::uint64_t value);
			/** @brief Advances the generator past the given number of outputs */
			void discard(std::uint64_t count);

		private:
			std::int32_t _refCount;
			// Extended: the generator JJ2+ documents (its default seed is 5489)
			std::mt19937_64 _random;
		};

		/**
		 * @brief Holds the behavior assigned to an object: a built-in id, a script function, or a script object
		 *
		 * Tagged-union-style value assigned to @ref jjOBJ::behavior that selects what drives an object each frame:
		 * a built-in behavior id, a custom script function, or a script object implementing the behavior interface.
		 * Assignment and conversion operators accept each form, and the held function/object reference is reference-
		 * counted so it survives as long as the behavior does.
		 */
		struct jjBEHAVIOR
		{
			/** @brief Constructs an empty behavior in place */
			static jjBEHAVIOR* Create(jjBEHAVIOR* self);
			/** @brief Constructs a behavior from a built-in behavior id in place */
			static jjBEHAVIOR* CreateFromBehavior(const std::uint32_t& behavior, jjBEHAVIOR* self);
			/** @brief Destroys a behavior in place */
			static void Destroy(jjBEHAVIOR* self);

			// Releases the held function/object reference. Runs both when AngelScript destroys a value (via Destroy)
			// and when an embedding object (jjOBJ::behavior) is destroyed.
			~jjBEHAVIOR();

			/** @brief Creates a new instance */
			jjBEHAVIOR() = default;
			// Copy must add a reference to the held function/object (rule of three, since the destructor releases)
			jjBEHAVIOR(const jjBEHAVIOR& other);

			jjBEHAVIOR& operator=(const jjBEHAVIOR& other);
			jjBEHAVIOR& operator=(std::uint32_t other);
			jjBEHAVIOR& operator=(asIScriptFunction* other);
			jjBEHAVIOR& operator=(asIScriptObject* other);
			bool operator==(const jjBEHAVIOR& other) const;
			bool operator==(std::uint32_t other) const;
			bool operator==(const asIScriptFunction* other) const;
			operator std::uint32_t();
			operator asIScriptFunction* ();
			operator asIScriptObject* ();
			/** @brief The script function or object for a script, which gets a reference of its own (Extended) */
			asIScriptFunction* CastToFunction() const;
			asIScriptObject* CastToObject() const;

			// A behavior is one of: a built-in behavior id (BEHAVIOR::Behavior), a custom script behavior function
			// (jjVOIDFUNCOBJ), or a script object implementing jjBEHAVIORINTERFACE. The function/object hold an
			// AngelScript reference (managed in Create/Destroy/operator=).
			std::uint32_t behaviorId = 0;
			asIScriptFunction* function = nullptr;
			asIScriptObject* object = nullptr;
		};

		/**
		 * @brief A single frame of a sprite animation
		 *
		 * Reference-counted handle to one frame within the global animation frame table, exposing its dimensions and
		 * the hotspot, coldspot and gun-muzzle offsets used when the frame is drawn or aimed. Also provides
		 * pixel-perfect collision testing against another frame. Obtained via `jjAnimFrames[index]`.
		 */
		class jjANIMFRAME
		{
		public:
			/** @brief Creates a new instance */
			jjANIMFRAME();
			~jjANIMFRAME();

			/** @brief Increments the reference count */
			void AddRef();
			/** @brief Decrements the reference count */
			void Release();

			jjANIMFRAME& operator=(const jjANIMFRAME& o);

			/** @brief Returns the animation frame at the specified global index */
			static jjANIMFRAME* get_jjAnimFrames(std::uint32_t index);

			/** @brief Horizontal hotspot offset */
			int16_t hotSpotX = 0;
			/** @brief Vertical hotspot offset */
			int16_t hotSpotY = 0;
			/** @brief Horizontal coldspot offset */
			int16_t coldSpotX = 0;
			/** @brief Vertical coldspot offset */
			int16_t coldSpotY = 0;
			/** @brief Horizontal gun muzzle offset */
			int16_t gunSpotX = 0;
			/** @brief Vertical gun muzzle offset */
			int16_t gunSpotY = 0;
			/** @brief Frame width in pixels */
			int16_t width = 0;
			/** @brief Frame height in pixels */
			int16_t height = 0;

			/** @brief Returns whether the frame contains transparency */
			bool get_transparent() const;
			/** @brief Sets whether the frame contains transparency */
			bool set_transparent(bool value);
			/** @brief Returns whether this frame collides with another frame at the given positions */
			bool doesCollide(std::int32_t xPos, std::int32_t yPos, std::int32_t direction, const jjANIMFRAME* frame2, std::int32_t xPos2, std::int32_t yPos2, std::int32_t direction2, bool always) const;
			bool doesCollideBox(std::int32_t xPos, std::int32_t yPos, std::int32_t direction, std::int32_t l2, std::int32_t t2, std::int32_t r2, std::int32_t b2, bool always) const;

			/** @{ @name Extended: the picture, read from its file once it's needed */

			bool Transparent = false;
			/** @brief Changes with the picture */
			std::uint32_t Version = 0;
			std::uint32_t GraphicsVersion = 0;
			std::unique_ptr<Resources::GenericGraphicResource> Graphics;

			void SetSource(const std::shared_ptr<Compatibility::JJ2Block>& images, std::int32_t imageAddr, std::int16_t newWidth, std::int16_t newHeight);
			void SetPixels(std::vector<std::uint8_t>&& pixels, std::int32_t newWidth, std::int32_t newHeight);
			const std::vector<std::uint8_t>& GetPixels() const;

			/** @} */

		private:
			std::int32_t _refCount;
			mutable std::shared_ptr<Compatibility::JJ2Block> _source;
			std::int32_t _imageAddr = 0;
			mutable std::vector<std::uint8_t> _pixels;
		};

		/**
		 * @brief A sprite animation consisting of a sequence of frames
		 *
		 * Reference-counted handle to one animation within the global animation table, exposing its frame count,
		 * playback speed and the index of its first @ref jjANIMFRAME. Scripts can load frames from a file into it or
		 * save it out. Obtained via `jjAnimations[index]`.
		 */
		class jjANIMATION
		{
		public:
			/** @brief Creates a new instance wrapping the animation at the given index */
			jjANIMATION(std::uint32_t index);
			~jjANIMATION();

			/** @brief Increments the reference count */
			void AddRef();
			/** @brief Decrements the reference count */
			void Release();

			jjANIMATION& operator=(const jjANIMATION& o);

			/** @brief Saves the animation to a file using the given palette */
			bool save(const String& filename, const jjPAL& palette) const;
			bool saveAs(const String& filename, std::int32_t format, const jjPAL& palette) const;
			/** @brief Loads animation frames from a file, overwriting starting at the given frame */
			bool load(const String& filename, std::int32_t hotSpotX, std::int32_t hotSpotY, std::int32_t coldSpotYOffset, std::int32_t firstFrameToOverwrite);

			/** @brief Returns the animation at the specified global index */
			static jjANIMATION* get_jjAnimations(std::uint32_t index);

			/** @brief Number of frames in the animation */
			std::uint16_t frameCount = 0;
			/** @brief Playback speed in frames per second */
			std::int16_t fps = 0;

			/** @brief Global index of the first frame */
			std::uint32_t FirstFrame = 0;

			/** @brief Returns the global index of the first frame */
			std::uint32_t get_firstFrame() const;
			/** @brief Sets the global index of the first frame */
			std::uint32_t set_firstFrame(std::uint32_t index);

			/** @brief Returns the global index of the first frame of the animation */
			std::uint32_t getAnimFirstFrame();

		private:
			std::int32_t _refCount;
			std::uint32_t _index;
		};

		/**
		 * @brief A set of related sprite animations
		 *
		 * Reference-counted handle to one animation set (e.g., an original JJ2 sprite set) within the global table,
		 * grouping a contiguous run of @ref jjANIMATION starting at `firstAnim`. Scripts can allocate empty animations
		 * or load them from a file into the set. Obtained via `jjAnimSets[index]`.
		 */
		/**
		 * @brief A tile's animation (Extended: JJ2+'s jjTILE)
		 *
		 * A handle made for each access (so two handles of one tile aren't the same object), holding the tile's number:
		 * a static tile, or `TILE::ANIMATED | index` for an animated one. What it reads and writes is the tile map's.
		 */
		class jjTILE
		{
		public:
			explicit jjTILE(std::uint16_t id) : tileID(id) {}

			void AddRef();
			void Release();

			std::uint8_t get_fps() const;
			std::uint8_t set_fps(std::uint8_t value);
			CScriptArray* getFrames() const;
			bool setFrames(const CScriptArray& frames, bool pingPong, std::uint16_t wait, std::uint16_t randomWait, std::uint16_t pingPongWait);

			static jjTILE* get_jjTiles(std::uint16_t id);
			static jjTILE* get_jjAnimatedTiles(std::uint16_t id);

			std::uint16_t tileID;

		private:
			std::int32_t _refCount = 1;
		};

		/** @brief One paragraph of a help page (JJ2+ `jjHELPPARAGRAPH`): text, an optional frame or animation, layout */
		class jjHELPPARAGRAPH
		{
		public:
			static jjHELPPARAGRAPH* CreateWithFrame(const String& text, jjANIMFRAME* image, std::uint32_t position, std::uint32_t textSize, std::uint32_t textAlignment);
			static jjHELPPARAGRAPH* CreateWithAnimation(const String& text, jjANIMATION* image, std::uint32_t position, std::uint32_t textSize, std::uint32_t textAlignment);
			~jjHELPPARAGRAPH();

			void AddRef();
			void Release();

			String text;
			jjANIMFRAME* frame = nullptr;
			jjANIMATION* animation = nullptr;
			std::uint32_t position = 0, textSize = 1, textAlignment = 0;

		private:
			std::int32_t _refCount = 1;
		};

		/** @brief A page of the Esc menu's help (JJ2+ `jjHELPPAGE`), filled in by `onHelp()`: its paragraphs, tags and title */
		class jjHELPPAGE
		{
		public:
			static jjHELPPAGE* Create(const CScriptArray& paragraphs, const String& tags, const String& title);
			~jjHELPPAGE();

			void AddRef();
			void Release();
			String get_tags() const { return tags; }

			SmallVector<jjHELPPARAGRAPH*, 0> paragraphs;
			String tags, title;

		private:
			std::int32_t _refCount = 1;
		};

		class jjANIMSET
		{
		public:
			/** @brief Creates a new instance wrapping the animation set at the given index */
			jjANIMSET(std::uint32_t index);
			~jjANIMSET();

			/** @brief Increments the reference count */
			void AddRef();
			/** @brief Decrements the reference count */
			void Release();

			/** @brief Returns the animation set at the specified global index */
			static jjANIMSET* get_jjAnimSets(std::uint32_t index);

			std::uint32_t get_firstAnim() const;
			std::uint32_t set_firstAnim(std::uint32_t value);

			/** @brief Returns the first animation of the set */
			std::uint32_t convertAnimSetToUint();

			/** @brief Loads animations from a file into this set, overwriting starting at the given animation */
			/** @brief Loads the animation set from a sprite sheet (Extended) */
			jjANIMSET* loadFromPixelMap(const jjPIXELMAP& spriteSheet, std::uint32_t frameWidth, std::uint32_t frameHeight, std::uint32_t frameSpacingX, std::uint32_t frameSpacingY, std::uint32_t startX, std::uint32_t startY, const CScriptArray& coldSpotYOffsets, std::int32_t firstAnimToOverwrite, std::int32_t firstFrameToOverwrite);
			jjANIMSET* load(std::uint32_t fileSetID, const String& filename, int32_t firstAnimToOverwrite, int32_t firstFrameToOverwrite);
			/** @brief Allocates animations in this set with the given per-animation frame counts */
			jjANIMSET* allocate(const CScriptArray& frameCounts);

			// Index of the first jjANIMATION belonging to this set (exposed as the `firstAnim` script property). Stored
			// explicitly so the property has real backing storage instead of aliasing the reference count.

		private:
			std::int32_t _refCount;
			std::uint32_t _index;
		};

		/**
		 * @brief Drawing surface used by scripts to render onto the HUD
		 *
		 * Short-lived surface handed to draw callbacks, bound to a @ref UI::HUD and a view rectangle. Its methods draw
		 * pixels, rectangles, tiles, sprites (plain, resized, rotated, vine) and text into that frame's HUD layer.
		 * Mirrors the original JJ2+ `jjCANVAS` passed to `onDraw*` hooks.
		 */
		struct jjCANVAS {
			/** @brief The HUD this canvas draws onto */
			UI::HUD* Hud;
			/** @brief The visible view rectangle */
			Rectf View;

			/** @brief Creates a new instance bound to the given HUD and view */
			jjCANVAS(UI::HUD* hud, const Rectf& view);

			/** @brief Draws a single colored pixel */
			void DrawPixel(std::int32_t xPixel, std::int32_t yPixel, std::uint8_t color, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws a filled colored rectangle */
			void DrawRectangle(std::int32_t xPixel, std::int32_t yPixel, std::int32_t width, std::int32_t height, std::uint8_t color, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws a sprite frame from an animation set */
			void DrawSprite(std::int32_t xPixel, std::int32_t yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, int8_t direction, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws the current frame of the given sprite */
			void DrawCurFrameSprite(std::int32_t xPixel, std::int32_t yPixel, std::uint32_t sprite, int8_t direction, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws a sprite frame scaled by the given factors */
			void DrawResizedSprite(std::int32_t xPixel, std::int32_t yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, float xScale, float yScale, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws the current frame of the given sprite scaled by the given factors */
			void DrawResizedCurFrameSprite(std::int32_t xPixel, std::int32_t yPixel, std::uint32_t sprite, float xScale, float yScale, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws a sprite frame rotated and scaled */
			void DrawTransformedSprite(std::int32_t xPixel, std::int32_t yPixel, std::int32_t setID, std::uint8_t animation, std::uint8_t frame, std::int32_t angle, float xScale, float yScale, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws the current frame of the given sprite rotated and scaled */
			void DrawTransformedCurFrameSprite(std::int32_t xPixel, std::int32_t yPixel, std::uint32_t sprite, std::int32_t angle, float xScale, float yScale, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws a swinging vine sprite */
			void DrawSwingingVine(std::int32_t xPixel, std::int32_t yPixel, std::uint32_t sprite, std::int32_t length, std::int32_t curvature, std::uint32_t mode, std::uint8_t param);

			/** @brief Draws a single tile from the tileset */
			void ExternalDrawTile(std::int32_t xPixel, std::int32_t yPixel, std::uint16_t tile, std::uint32_t tileQuadrant);
			/** @brief Draws text using the given built-in font size */
			void DrawTextBasicSize(std::int32_t xPixel, std::int32_t yPixel, const String& text, std::uint32_t size, std::uint32_t mode, std::uint8_t param);
			/** @brief Draws text with a custom appearance using the given built-in font size */
			void DrawTextExtSize(std::int32_t xPixel, std::int32_t yPixel, const String& text, std::uint32_t size, const jjTEXTAPPEARANCE& appearance, std::uint8_t param1, std::uint32_t mode, std::uint8_t param);

			/** @brief Draws text using the given animation as a font */
			void drawString(std::int32_t xPixel, std::int32_t yPixel, const String& text, const jjANIMATION& animation, std::uint32_t mode, std::uint8_t param);

			/** @brief Draws text with a custom appearance using the given animation as a font */
			void drawStringEx(std::int32_t xPixel, std::int32_t yPixel, const String& text, const jjANIMATION& animation, const jjTEXTAPPEARANCE& appearance, std::uint8_t param1, std::uint32_t spriteMode, std::uint8_t param2);

			/** @brief Draws text directly into the level using the given animation as a font */
			static void jjDrawString(float xPixel, float yPixel, const String& text, const jjANIMATION& animation, std::uint32_t mode, std::uint8_t param, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
			/** @brief Draws text with a custom appearance directly into the level using the given animation as a font */
			static void jjDrawStringEx(float xPixel, float yPixel, const String& text, const jjANIMATION& animation, const jjTEXTAPPEARANCE& appearance, std::uint8_t param1, std::uint32_t spriteMode, std::uint8_t param2, std::int8_t layerZ, std::uint8_t layerXY, std::int8_t playerID);
			/** @brief Returns the rendered width of the text in pixels */
			static int jjGetStringWidth(const String& text, const jjANIMATION& animation, const jjTEXTAPPEARANCE& style);
		};

		class jjOBJ;
		class jjPLAYER;
		// Native actor that hosts a script-controlled jjOBJ (defined in JJ2PlusDefinitions.cpp)
		class ScriptLegacyObject;

		using jjVOIDFUNCOBJ = void(*)(jjOBJ* obj);

		/**
		 * @brief A level object (actor) controllable from scripts
		 *
		 * Reference-counted script view of an in-level object (enemy, pickup, projectile, etc.), mirroring the original
		 * JJ2+ `jjOBJ`. Exposes position, speed, acceleration, animation, energy, lighting and the handling flags that
		 * govern collisions with players, bullets and blasts, plus its @ref jjBEHAVIOR. Static helpers spawn, delete
		 * and kill objects; live ones are reached through `jjObjects[id]`.
		 */
		class jjOBJ
		{
			friend class ScriptLegacyObject;
			friend class Jazz2::Scripting::LevelScriptLoader;

		public:
			/** @brief Creates a new instance */
			jjOBJ();
			~jjOBJ();

			/** @brief Increments the reference count */
			void AddRef();

			/** @brief Decrements the reference count */
			void Release();

			/** @brief Returns whether the object is currently active */
			bool get_isActive() const;

			/** @brief Handles a collision against the target object and returns the object that was hit */
			jjOBJ* objectHit(jjOBJ* target, std::uint32_t playerHandling);
			/** @brief Destroys nearby objects (and optionally tiles) within the given distance */
			void blast(std::int32_t maxDistance, bool blastObjects);

			/** @brief The behavior driving this object each frame */
			jjBEHAVIOR behavior;

			/** @brief Runs the given built-in behavior id once, optionally drawing the object */
			void behave1(std::uint32_t behavior, bool draw);
			/** @brief Runs the given behavior once, optionally drawing the object */
			void behave2(jjBEHAVIOR behavior, bool draw);
			/** @brief Runs the given behavior function once, optionally drawing the object */
			void behave3(jjVOIDFUNCOBJ behavior, bool draw);

			/** @brief Spawns a new object with a built-in behavior and returns its object id */
			static std::int32_t jjAddObject(std::uint8_t eventID, float xPixel, float yPixel, std::uint16_t creatorID, std::uint32_t creatorType, std::uint32_t behavior);
			/** @brief Spawns a new object with a custom behavior function and returns its object id */
			static std::int32_t jjAddObjectEx(std::uint8_t eventID, float xPixel, float yPixel, std::uint16_t creatorID, std::uint32_t creatorType, jjVOIDFUNCOBJ behavior);

			/** @brief Deletes the object with the given id */
			static void jjDeleteObject(std::int32_t objectID);
			/** @brief Kills the object with the given id */
			static void jjKillObject(std::int32_t objectID);

			/** @brief Original (spawn) horizontal position in pixels */
			float xOrg = 0;
			/** @brief Original (spawn) vertical position in pixels */
			float yOrg = 0;
			/** @brief Current horizontal position in pixels */
			float xPos = 0;
			/** @brief Current vertical position in pixels */
			float yPos = 0;
			/** @brief Horizontal speed in pixels per frame */
			float xSpeed = 0;
			/** @brief Vertical speed in pixels per frame */
			float ySpeed = 0;
			/** @brief Horizontal acceleration in pixels per frame */
			float xAcc = 0;
			/** @brief Vertical acceleration in pixels per frame */
			float yAcc = 0;
			/** @brief General-purpose counter used by behaviors */
			std::int32_t counter = 0;
			/** @brief Current sprite frame index */
			std::uint32_t curFrame = 0;

			/** @brief Advances and returns the current animation frame, optionally changing it */
			std::uint32_t determineCurFrame(bool change);

			/** @brief Number of frames the object has existed */
			std::int32_t age = 0;
			/** @brief Object id of the creator */
			std::int32_t creator = 0;

			/** @brief Returns the id of the object that created this one */
			std::uint16_t get_creatorID() const;
			/** @brief Sets the id of the object that created this one */
			std::uint16_t set_creatorID(std::uint16_t value) const;
			/** @brief Returns the type of the creator */
			std::uint32_t get_creatorType() const;
			/** @brief Sets the type of the creator */
			std::uint32_t set_creatorType(std::uint32_t value) const;

			/** @brief Current animation index */
			int16_t curAnim = 0;

			/** @brief Selects and returns the current animation, optionally changing it */
			int16_t determineCurAnim(std::uint8_t setID, std::uint8_t animation, bool change);

			/** @brief Animation played when the object is killed */
			std::uint16_t killAnim = 0;
			/** @brief Number of frames the object remains frozen */
			std::uint8_t freeze = 0;
			/** @brief Light type emitted by the object */
			std::uint8_t lightType = 0;
			/** @brief Current frame id within the animation */
			std::int8_t frameID = 0;
			/** @brief Number of frames during which the object cannot be hit */
			std::int8_t noHit = 0;

			/** @brief Returns how the object responds to bullets */
			std::uint32_t get_bulletHandling();
			/** @brief Sets how the object responds to bullets */
			std::uint32_t set_bulletHandling(std::uint32_t value);
			/** @brief Returns whether bullets ricochet off the object */
			bool get_ricochet();
			/** @brief Sets whether bullets ricochet off the object */
			bool set_ricochet(bool value);
			/** @brief Returns whether the object can be frozen */
			bool get_freezable();
			/** @brief Sets whether the object can be frozen */
			bool set_freezable(bool value);
			/** @brief Returns whether the object can be destroyed by a blast */
			bool get_blastable();
			/** @brief Sets whether the object can be destroyed by a blast */
			bool set_blastable(bool value);

			/** @brief Remaining health of the object */
			std::int8_t energy = 0;
			/** @brief Brightness of the light emitted by the object */
			std::int8_t light = 0;
			/** @brief Object category/type */
			std::uint8_t objType = 0;

			/** @brief Returns how the object responds to player contact */
			std::uint32_t get_playerHandling();
			/** @brief Sets how the object responds to player contact */
			std::uint32_t set_playerHandling(std::uint32_t value);
			/** @brief Returns whether the object can be targeted */
			bool get_isTarget();
			/** @brief Sets whether the object can be targeted */
			bool set_isTarget(bool value);
			/** @brief Returns whether the object triggers nearby TNT */
			bool get_triggersTNT();
			/** @brief Sets whether the object triggers nearby TNT */
			bool set_triggersTNT(bool value);
			/** @brief Returns whether the object deactivates when off screen */
			bool get_deactivates();
			/** @brief Sets whether the object deactivates when off screen */
			bool set_deactivates(bool value);
			/** @brief Returns whether collisions are handled by the script */
			bool get_scriptedCollisions();
			/** @brief Sets whether collisions are handled by the script */
			bool set_scriptedCollisions(bool value);

			/** @brief Current behavior state */
			std::int8_t state = 0;
			/** @brief Score points awarded when the object is destroyed */
			std::uint16_t points = 0;
			/** @brief Event id the object was spawned from */
			std::uint8_t eventID = 0;
			/** @brief Facing direction of the object */
			std::int8_t direction = 0;
			/** @brief Number of frames since the object was last hit */
			std::uint8_t justHit = 0;
			/** @brief Previous behavior state */
			std::int8_t oldState = 0;
			/** @brief Animation playback speed */
			std::int32_t animSpeed = 0;
			/** @brief General-purpose value used by behaviors */
			std::int32_t special = 0;

			/** @brief Returns the value of a custom per-object variable */
			std::int32_t get_var(std::uint8_t x);
			/** @brief Sets the value of a custom per-object variable */
			std::int32_t set_var(std::uint8_t x, std::int32_t value);

			/** @brief Amount of damage the object deals on contact */
			std::uint8_t doesHurt = 0;
			/** @brief Counter value at which the object's counter is considered complete */
			std::uint8_t counterEnd = 0;
			/** @brief Unique id of the object */
			std::int16_t objectID = 0;

			/** @brief Draws the object this frame */
			std::int32_t draw();
			/** @brief Makes the object behave as a solid obstacle */
			std::int32_t beSolid(bool shouldCheckForStompingLocalPlayers);
			/** @brief Makes the object behave as a moving platform */
			void bePlatform(float xOld, float yOld, std::int32_t width, std::int32_t height);
			/** @brief Stops the object from acting as a platform */
			void clearPlatform();
			/** @brief Snaps the object onto the ground below it */
			void putOnGround(bool precise);
			/** @brief Bounces the object as a ricocheting bullet */
			bool ricochet();
			/** @brief Unfreezes the object with the given shatter style */
			std::int32_t unfreeze(std::int32_t style);
			/** @brief Removes the object from the level */
			void deleteObject();
			/** @brief Deactivates the object */
			void deactivate();
			/** @brief Advances the object along its predefined path */
			void pathMovement();
			/** @brief Fires a bullet from the object and returns the new bullet's id */
			std::int32_t fireBullet(std::uint8_t eventID);
			/** @brief Spawns a pixel-explosion particle effect for the object */
			void particlePixelExplosion(std::int32_t style);
			/** @brief Grants the object as a pickup to the given player */
			void grantPickup(jjPLAYER* player, std::int32_t frequency);
			/** @brief Takes the behavior and handling of a preset (`jjObjectPresets[id]`) for an object it spawns (Extended) */
			void CopyPresetFrom(const jjOBJ* preset);

			/** @brief Returns the id of the nearest player within the given distance */
			std::int32_t findNearestPlayer(std::int32_t maxDistance) const;
			/** @brief Returns the id of the nearest player within the given distance and outputs the distance */
			std::int32_t findNearestPlayerEx(std::int32_t maxDistance, std::int32_t& foundDistance) const;

			/** @brief Returns whether this object collides with another object */
			bool doesCollide(const jjOBJ* object, bool always) const;
			/** @brief Returns whether this object collides with the given player */
			bool doesCollidePlayer(const jjPLAYER* object, bool always) const;

		private:
			std::int32_t _refCount;
			// The hosting actor while this is a live script-controlled object (null once despawned); set by the wrapper
			ScriptLegacyObject* _wrapper = nullptr;
			// Extended: a natively-spawned object whose actor exists
			bool _nativeActive = false;

			// Script-facing per-object state. The native engine doesn't act on most of these for script-spawned objects,
			// but scripts read/write them constantly (state machines lean on var[]), so they're stored for round-trip use.
			static constexpr std::int32_t MaxVars = 16;
			std::int32_t _vars[MaxVars] = {};
			// Mutable: set_creatorID/set_creatorType are declared const (to match the JJ2+ registration) but still store
			mutable std::uint16_t _creatorID = 0;
			mutable std::uint32_t _creatorType = 0;
			std::uint32_t _bulletHandling = 0;
			std::uint32_t _playerHandling = 0;
			bool _ricochetProp = false;
			// Extended: jjGameTicks of the last ricochet() (it works once every 8 ticks)
			std::int32_t _lastRicochetTick = INT32_MIN / 2;
			bool _freezable = true;
			bool _blastable = true;
			bool _isTarget = false;
			bool _triggersTNT = false;
			bool _deactivates = true;
			bool _scriptedCollisions = false;
		};

		/** @brief Per-particle data for a pixel particle */
		struct jjPARTICLEPIXEL
		{
			/** @brief Size of the pixel cluster */
			std::uint8_t size;

			/** @brief Returns the color of the pixel at the given index */
			std::uint8_t get_color(std::int32_t i) const;
			/** @brief Sets the color of the pixel at the given index */
			std::uint8_t set_color(std::int32_t i, std::uint8_t value);

		private:
			std::uint8_t _colors[8];
		};

		/** @brief Per-particle data for a fire particle */
		struct jjPARTICLEFIRE
		{
			/** @brief Size of the particle */
			std::uint8_t size;
			/** @brief Current color index */
			std::uint8_t color;
			/** @brief Final color index the particle fades toward */
			std::uint8_t colorStop;
			/** @brief Per-frame change applied to the color */
			std::int8_t colorDelta;
		};

		/** @brief Per-particle data for a smoke particle */
		struct jjPARTICLESMOKE
		{
			/** @brief Frames remaining before the particle expires */
			std::uint8_t countdown;
		};

		/** @brief Per-particle data for an ice trail particle */
		struct jjPARTICLEICETRAIL
		{
			/** @brief Current color index */
			std::uint8_t color;
			/** @brief Final color index the particle fades toward */
			std::uint8_t colorStop;
			/** @brief Per-frame change applied to the color */
			std::int8_t colorDelta;
		};

		/** @brief Per-particle data for a spark particle */
		struct jjPARTICLESPARK
		{
			/** @brief Current color index */
			std::uint8_t color;
			/** @brief Final color index the particle fades toward */
			std::uint8_t colorStop;
			/** @brief Per-frame change applied to the color */
			std::int8_t colorDelta;
		};

		/** @brief Per-particle data for a text (score) particle */
		struct jjPARTICLESTRING
		{
			/** @brief Returns the displayed text */
			String get_text() const;
			/** @brief Sets the displayed text */
			void set_text(String text);

		private:
			char _text[9];
		};

		/** @brief Per-particle data for a snow particle */
		struct jjPARTICLESNOW
		{
			/** @brief Current animation frame */
			std::uint8_t frame;
			/** @brief Counter advancing the animation */
			std::uint8_t countup;
			/** @brief Frames remaining before the particle expires */
			std::uint8_t countdown;
			/** @brief Base animation frame index */
			std::uint16_t frameBase;
		};

		/** @brief Per-particle data for a rain particle */
		struct jjPARTICLERAIN
		{
			/** @brief Current animation frame */
			std::uint8_t frame;
			/** @brief Base animation frame index */
			std::uint16_t frameBase;
		};

		/** @brief Per-particle data for a flower particle */
		struct jjPARTICLEFLOWER
		{
			/** @brief Size of the particle */
			std::uint8_t size;
			/** @brief Color index */
			std::uint8_t color;
			/** @brief Current rotation angle */
			std::uint8_t angle;
			/** @brief Rotation speed */
			std::int8_t angularSpeed;
			/** @brief Number of petals */
			std::uint8_t petals;
		};

		/** @brief Per-particle data for a star particle */
		struct jjPARTICLESTAR
		{
			/** @brief Size of the particle */
			std::uint8_t size;
			/** @brief Color index */
			std::uint8_t color;
			/** @brief Current rotation angle */
			std::uint8_t angle;
			/** @brief Rotation speed */
			std::int8_t angularSpeed;
			/** @brief Current animation frame */
			std::uint8_t frame;
			/** @brief Counter toward the next color change */
			std::uint8_t colorChangeCounter;
			/** @brief Number of frames between color changes */
			std::uint8_t colorChangeInterval;
		};

		/** @brief Per-particle data for a leaf particle */
		struct jjPARTICLELEAF
		{
			/** @brief Current animation frame */
			std::uint8_t frame;
			/** @brief Counter advancing the animation */
			std::uint8_t countup;
			/** @brief Whether the particle ignores collision */
			bool noclip;
			/** @brief Height at which the particle settles */
			std::uint8_t height;
			/** @brief Base animation frame index */
			std::uint16_t frameBase;
		};

		/** @brief Per-particle data for a fragment of a tile */
		struct jjPARTICLETILE
		{
			/** @brief Quarter of the tile */
			std::uint8_t quadrant;
			/** @brief Tile number, low and high byte */
			std::uint8_t tile[2];

			std::uint16_t get_tileID() const;
			std::uint16_t set_tileID(std::uint16_t value);
		};

		/** @brief A visual particle in the level (see @ref ScriptParticles) */
		class jjPARTICLE
		{
		public:
			/** @brief Horizontal position in pixels */
			float xPos;
			/** @brief Vertical position in pixels */
			float yPos;
			/** @brief Horizontal speed in pixels per tick */
			float xSpeed;
			/** @brief Vertical speed in pixels per tick */
			float ySpeed;
			/** @brief Type of the particle, 0 if there is none */
			std::uint8_t particleType;
			/** @brief Whether the particle has not moved yet */
			bool active;
			/** @brief Type-specific particle data, one of the structures above */
			std::uint8_t GENERIC[9];
		};

		/**
		 * @brief A player in the level
		 *
		 * Primary script interface to a player, wrapping an engine @ref Actors::Player and mirroring the original JJ2+
		 * `jjPLAYER`. Exposes position, speed, health, lives, score, weapons/ammo, the active character and a large set
		 * of state queries and actions (freeze, morph, sugar rush, warps, etc.). The level loader owns one backing
		 * instance per player (see @ref LevelScriptLoader::GetPlayerBackingStore), reached from script via `jjPlayers`.
		 */
		class jjPLAYER
		{
			friend class Jazz2::Scripting::LevelScriptLoader;
			friend class jjLAYER;	// jjLAYER::getXPosition/getYPosition read the player's camera

		private:
			bool _antiGrav = false;
			std::uint32_t _spriteMode = 17;	// SPRITE::PLAYER
			std::uint8_t _spriteParam = 0;
			String _name;

		public:
			/** @brief Creates a new instance wrapping the given engine player */
			jjPLAYER(LevelScriptLoader* levelScripts, Actors::Player* player);
			~jjPLAYER();

			jjPLAYER& operator=(const jjPLAYER& o);

			/** @brief Returns the player's score */
			std::int32_t get_score() const;
			/** @brief Sets the player's score */
			std::int32_t set_score(std::int32_t value);
			/** @brief Returns the score currently shown on the HUD */
			std::int32_t get_scoreDisplayed() const;
			/** @brief Sets the score currently shown on the HUD */
			std::int32_t set_scoreDisplayed(std::int32_t value);

			/** @brief Sets the player's score */
			std::int32_t setScore(std::int32_t value);

			/** @brief Returns the horizontal position in pixels */
			float get_xPos() const;
			/** @brief Sets the horizontal position in pixels */
			float set_xPos(float value);
			/** @brief Returns the vertical position in pixels */
			float get_yPos() const;
			/** @brief Sets the vertical position in pixels */
			float set_yPos(float value);
			/** @brief Returns the horizontal acceleration */
			float get_xAcc() const;
			/** @brief Sets the horizontal acceleration */
			float set_xAcc(float value);
			/** @brief Returns the vertical acceleration */
			float get_yAcc() const;
			/** @brief Sets the vertical acceleration */
			float set_yAcc(float value);
			/** @brief Returns the original (spawn) horizontal position */
			float get_xOrg() const;
			/** @brief Sets the original (spawn) horizontal position */
			float set_xOrg(float value);
			/** @brief Returns the original (spawn) vertical position */
			float get_yOrg() const;
			/** @brief Sets the original (spawn) vertical position */
			float set_yOrg(float value);
			/** @brief Returns the horizontal speed */
			float get_xSpeed();
			/** @brief Sets the horizontal speed */
			float set_xSpeed(float value);
			/** @brief Returns the vertical speed */
			float get_ySpeed();
			/** @brief Sets the vertical speed */
			float set_ySpeed(float value);

			/** @brief Vertical speed gained on a jump (-10 by default) */
			float get_jumpStrength() const;
			/** @brief Sets the vertical speed gained on a jump */
			float set_jumpStrength(float value);
			/** @brief Number of frames the player remains frozen */
			std::int8_t frozen = 0;

			/** @brief Freezes or unfreezes the player */
			void freeze(bool frozen);
			/** @brief Returns the tile the player currently occupies */
			std::int32_t get_currTile();
			/** @brief Starts a sugar rush lasting the given number of ticks */
			bool startSugarRush(std::int32_t time);
			/** @brief Returns the player's health */
			std::int8_t get_health() const;
			/** @brief Sets the player's health */
			std::int8_t set_health(std::int8_t value);

			/** @brief Id of the warp the player is using */
			std::int32_t warpID = 0;

			/** @brief Returns the player's fast-fire level */
			std::int32_t get_fastfire() const;
			/** @brief Sets the player's fast-fire level */
			std::int32_t set_fastfire(std::int32_t value);
			/** @brief Returns the currently selected weapon */
			std::int8_t get_currWeapon() const;
			/** @brief Sets the currently selected weapon */
			std::int8_t set_currWeapon(std::int8_t value);

			//std::int32_t get_lives() const;
			//std::int32_t set_lives(std::int32_t value);
			/** @brief Number of remaining lives */
			std::int32_t lives = 0;

			/** @brief Returns the remaining invincibility duration */
			std::int32_t get_invincibility() const;
			/** @brief Sets the remaining invincibility duration */
			std::int32_t set_invincibility(std::int32_t value);
			/** @brief Returns the remaining blink (post-hit flicker) duration */
			std::int32_t get_blink() const;
			/** @brief Sets the remaining blink (post-hit flicker) duration */
			std::int32_t set_blink(std::int32_t value);
			/** @brief Extends the player's invincibility by the given duration */
			std::int32_t extendInvincibility(std::int32_t duration);
			/** @brief Returns the player's food count */
			std::int32_t get_food() const;
			/** @brief Sets the player's food count */
			std::int32_t set_food(std::int32_t value);
			/** @brief Returns the player's coin count */
			std::int32_t get_coins() const;
			/** @brief Sets the player's coin count */
			std::int32_t set_coins(std::int32_t value);
			/** @brief Spends the given number of coins if the player has enough */
			bool testForCoins(std::int32_t numberOfCoins);
			/** @brief Returns the player's gem count of the given type */
			std::int32_t get_gems(std::uint32_t type) const;
			/** @brief Sets the player's gem count of the given type */
			std::int32_t set_gems(std::uint32_t type, std::int32_t value);
			/** @brief Spends the given number of gems of a type if the player has enough */
			bool testForGems(std::int32_t numberOfGems, std::uint32_t type);

			/** @brief Returns the active shield type */
			std::int32_t get_shieldType() const;
			/** @brief Sets the active shield type */
			std::int32_t set_shieldType(std::int32_t value);
			/** @brief Returns the remaining shield duration */
			std::int32_t get_shieldTime() const;
			/** @brief Sets the remaining shield duration */
			std::int32_t set_shieldTime(std::int32_t value);
			/** @brief Returns the remaining roll duration */
			std::int32_t get_rolling() const;
			/** @brief Sets the remaining roll duration */
			std::int32_t set_rolling(std::int32_t value);

			/** @brief Index of the boss assigned to the player */
			std::int32_t bossNumber = 0;
			/** @brief Object id of the player's boss */
			std::int32_t boss = 0;
			/** @brief Whether the player's boss is active */
			bool bossActive = false;
			/** @brief Facing direction of the player */
			std::int8_t direction = 0;
			/** @brief Object id of the platform the player is standing on */
			std::int32_t platform = 0;
			/** @brief Capture-the-flag flag state */
			std::int32_t flag = 0;
			/** @brief Network client id of the player */
			std::int32_t clientID = 0;

			/** @brief Returns the player's id */
			std::int8_t get_playerID() const;
			/** @brief Returns the player's local id */
			std::int32_t get_localPlayerID() const;

			/** @brief The slot of `jjPlayers[]` this stands for when no player is there (`_player` is null) */
			std::int32_t _slot = -1;

			/** @brief Team the player belongs to (`TEAM::Color`: a whole int, as the script reads it) */
			std::int32_t team = 0;
			/** @brief Returns whether the player is in the red team */
			bool get_teamRed() const { return team == 1; }

			/** @brief Returns whether the player is running */
			bool get_running() const;
			/** @brief Sets whether the player is running */
			bool set_running(bool value);

			/** @brief Remaining special-jump duration */
			std::int32_t specialJump = 0;

			/** @brief Returns the remaining stoned (dizzy) duration */
			std::int32_t get_stoned();
			/** @brief Sets the remaining stoned (dizzy) duration */
			std::int32_t set_stoned(std::int32_t value);

			/** @brief Remaining buttstomp duration */
			std::int32_t buttstomp = 0;
			/** @brief Remaining helicopter (copter) duration */
			std::int32_t helicopter = 0;
			/** @brief Elapsed helicopter (copter) time */
			std::int32_t helicopterElapsed = 0;
			/** @brief Active special move */
			std::int32_t specialMove = 0;
			/** @brief Number of frames the player has been idle */
			std::int32_t idle = 0;

			/** @brief Moves the player through a sucker tube at the given speed */
			void suckerTube(std::int32_t xSpeed, std::int32_t ySpeed, bool center, bool noclip, bool trigSample);
			/** @brief Spins the player off a pole at the given speed */
			void poleSpin(float xSpeed, float ySpeed, std::uint32_t delay);
			/** @brief Bounces the player off a spring at the given speed */
			void spring(float xSpeed, float ySpeed, bool keepZeroSpeeds, bool sample);

			/** @brief Whether the player is local to this client */
			bool isLocal = true;
			/** @brief Whether the player is currently active */
			bool isActive = true;

			/** @brief Returns whether the player is still connecting */
			bool get_isConnecting() const;
			/** @brief Returns whether the player is idle */
			bool get_isIdle() const;
			/** @brief Returns whether the player is out of the game */
			bool get_isOut() const;
			/** @brief Returns whether the player is spectating */
			bool get_isSpectating() const;
			/** @brief Returns whether the player is currently in the game */
			bool get_isInGame() const;

			/** @brief Returns the player's display name */
			String get_name() const;
			/** @brief Returns the player's name without formatting codes */
			String get_nameUnformatted() const;
			/** @brief Sets the player's display name */
			bool setName(const String& name);
			/** @brief Returns the brightness of the light around the player */
			std::int8_t get_light() const;
			/** @brief Sets the brightness of the light around the player */
			std::int8_t set_light(std::int8_t value);
			/** @brief Returns the packed fur (recolor) value */
			std::uint32_t get_fur() const;
			/** @brief Returns the kind of light of the player */
			std::uint32_t get_lightType() const;
			/** @brief Sets the kind of light of the player */
			std::uint32_t set_lightType(std::uint32_t value);
			/** @brief Sets the packed fur (recolor) value */
			std::uint32_t set_fur(std::uint32_t value);
			/** @brief Outputs the player's four fur (recolor) palette indices */
			void getFur(std::uint8_t& a, std::uint8_t& b, std::uint8_t& c, std::uint8_t& d) const;
			/** @brief Sets the player's four fur (recolor) palette indices */
			void setFur(std::uint8_t a, std::uint8_t b, std::uint8_t c, std::uint8_t d);

			/** @brief Returns whether the player is prevented from firing */
			bool get_noFire() const;
			/** @brief Sets whether the player is prevented from firing */
			bool set_noFire(bool value);
			/** @brief Returns whether anti-gravity is active */
			bool get_antiGrav() const;
			/** @brief Sets whether anti-gravity is active */
			bool set_antiGrav(bool value);
			/** @brief Returns whether the player is invisible */
			bool get_invisibility() const;
			/** @brief Sets whether the player is invisible */
			bool set_invisibility(bool value);
			/** @brief Returns whether noclip mode is active */
			bool get_noclipMode() const;
			/** @brief Sets whether noclip mode is active */
			bool set_noclipMode(bool value);
			/** @brief Returns the player's lighting level */
			std::uint8_t get_lighting() const;
			/** @brief Sets the player's lighting level */
			std::uint8_t set_lighting(std::uint8_t value);
			/** @brief Resets the player's lighting to the default level */
			std::uint8_t resetLight();

			/** @brief Returns whether the left key is pressed */
			bool get_playerKeyLeftPressed();
			/** @brief Returns whether the right key is pressed */
			bool get_playerKeyRightPressed();
			/** @brief Returns whether the up key is pressed */
			bool get_playerKeyUpPressed();
			/** @brief Returns whether the down key is pressed */
			bool get_playerKeyDownPressed();
			/** @brief Returns whether the fire key is pressed */
			bool get_playerKeyFirePressed();
			/** @brief Returns whether the weapon-select key is pressed */
			bool get_playerKeySelectPressed();
			/** @brief Returns whether the jump key is pressed */
			bool get_playerKeyJumpPressed();
			/** @brief Returns whether the run key is pressed */
			bool get_playerKeyRunPressed();
			/** @brief Sets whether the left key is pressed */
			bool set_playerKeyLeftPressed(bool value);
			/** @brief Sets whether the right key is pressed */
			bool set_playerKeyRightPressed(bool value);
			/** @brief Sets whether the up key is pressed */
			bool set_playerKeyUpPressed(bool value);
			/** @brief Sets whether the down key is pressed */
			bool set_playerKeyDownPressed(bool value);
			/** @brief Sets whether the fire key is pressed */
			bool set_playerKeyFirePressed(bool value);
			/** @brief Sets whether the weapon-select key is pressed */
			bool set_playerKeySelectPressed(bool value);
			/** @brief Sets whether the jump key is pressed */
			bool set_playerKeyJumpPressed(bool value);
			/** @brief Sets whether the run key is pressed */
			bool set_playerKeyRunPressed(bool value);

			/** @brief Returns the sprite mode the player is drawn with (Extended: kept for the script, not drawn yet) */
			std::uint32_t get_spriteMode() const { return _spriteMode; }
			/** @brief Sets the sprite mode the player is drawn with */
			std::uint32_t set_spriteMode(std::uint32_t value) { return (_spriteMode = value); }
			/** @brief Returns the parameter of the sprite mode */
			std::uint8_t get_spriteParam() const { return _spriteParam; }
			/** @brief Sets the parameter of the sprite mode */
			std::uint8_t set_spriteParam(std::uint8_t value) { return (_spriteParam = value); }

			/** @brief Returns whether the player has the powerup for the given weapon */
			bool get_powerup(std::uint8_t index);
			/** @brief Sets whether the player has the powerup for the given weapon */
			bool set_powerup(std::uint8_t index, bool value);
			/** @brief Returns the ammo count for the given weapon */
			std::int32_t get_ammo(std::uint8_t index) const;
			/** @brief Sets the ammo count for the given weapon */
			std::int32_t set_ammo(std::uint8_t index, std::int32_t value);
			std::int32_t get_max_ammunition(std::uint8_t index) const;

			/** @brief Moves the player by the given pixel offset */
			bool offsetPosition(std::int32_t xPixels, std::int32_t yPixels);
			/** @brief Warps the player to the given tile coordinates */
			bool warpToTile(std::int32_t xTile, std::int32_t yTile, bool fast);
			/** @brief Warps the player to the warp target with the given id */
			bool warpToID(std::uint8_t warpID, bool fast);

			/** @brief Morphs the player into a random character */
			std::uint32_t morph(bool rabbitsOnly, bool morphEffect);
			/** @brief Morphs the player into the given character */
			std::uint32_t morphTo(std::uint32_t charNew, bool morphEffect);
			/** @brief Reverts the player to the original character */
			std::uint32_t revertMorph(bool morphEffect);
			/** @brief Returns the player's current character */
			std::uint32_t get_charCurr() const;

			/** @brief The player's original character */
			std::uint32_t charOrig = 0;

			/** @brief Kills the player */
			void kill();
			/** @brief Damages the player and returns whether the hit was applied */
			bool hurt(std::int8_t damage, bool forceHurt, jjPLAYER* attacker);

			/** @brief Returns the state of the player's timer */
			std::uint32_t get_timerState() const;
			/** @brief Returns whether the timer persists across levels */
			bool get_timerPersists() const;
			/** @brief Sets whether the timer persists across levels */
			bool set_timerPersists(bool value);
			/** @brief Starts the player's timer for the given number of ticks */
			std::uint32_t timerStart(std::int32_t ticks, bool startPaused);
			/** @brief Pauses the player's timer */
			std::uint32_t timerPause();
			/** @brief Resumes the player's timer */
			std::uint32_t timerResume();
			/** @brief Stops the player's timer */
			std::uint32_t timerStop();
			/** @brief Returns the time remaining on the player's timer */
			std::int32_t get_timerTime() const;
			/** @brief Sets the time remaining on the player's timer */
			std::int32_t set_timerTime(std::int32_t value);
			/** @brief Sets the script function called when the timer ends, by name */
			void timerFunction(const String& functionName);
			/** @brief Sets the script function called when the timer ends, by pointer */
			void timerFunctionPtr(void* function);
			/** @brief Sets the script function called when the timer ends, by function pointer */
			void timerFunctionFuncPtr(void* function);

			/** @brief Activates or deactivates the player's boss */
			bool activateBoss(bool activate);
			/** @brief Limits horizontal camera scrolling to the given region */
			bool limitXScroll(std::uint16_t left, std::uint16_t width);
			/** @brief Freezes the camera at the given fixed position */
			void cameraFreezeFF(float xPixel, float yPixel, bool centered, bool instant);
			/** @brief Freezes the camera, leaving the horizontal axis tracking the player */
			void cameraFreezeBF(bool xUnfreeze, float yPixel, bool centered, bool instant);
			/** @brief Freezes the camera, leaving the vertical axis tracking the player */
			void cameraFreezeFB(float xPixel, bool yUnfreeze, bool centered, bool instant);
			/** @brief Freezes the camera, leaving both axes optionally tracking the player */
			void cameraFreezeBB(bool xUnfreeze, bool yUnfreeze, bool centered, bool instant);
			/** @brief Unfreezes the camera */
			void cameraUnfreeze(bool instant);
			/** @brief Shows the given text to the player */
			void showText(const String& text, std::uint32_t size);
			/** @brief Shows a string from the level text bank to the player */
			void showTextByID(std::uint32_t textID, std::uint32_t offset, std::uint32_t size);

			/** @brief Returns the remaining fly (airboard) duration */
			/** @brief Object number of the script platform the player stands on, 0 if none (Extended) */
			std::int32_t get_platform() const;
			/** @brief Setting it to 0 makes the player let go of its platform (Extended) */
			std::int32_t set_platform(std::int32_t value);
			std::uint32_t get_fly() const;
			/** @brief Sets the remaining fly (airboard) duration */
			std::uint32_t set_fly(std::uint32_t value);

			/** @brief Fires a bullet in the given direction and returns the new bullet's id */
			std::int32_t fireBulletDirection(std::uint8_t gun, bool depleteAmmo, bool requireAmmo, std::uint32_t direction);
			/** @brief Fires a bullet at the given angle and returns the new bullet's id */
			std::int32_t fireBulletAngle(std::uint8_t gun, bool depleteAmmo, bool requireAmmo, float angle);

			/** @brief Horizontal position of the player's split-screen subscreen */
			std::int32_t subscreenX = 0;
			/** @brief Vertical position of the player's split-screen subscreen */
			std::int32_t subscreenY = 0;

			/** @brief Returns the camera's horizontal position */
			float get_cameraX() const;
			/** @brief Returns the camera's vertical position */
			float get_cameraY() const;
			/** @brief Returns the number of times the player has died */
			std::int32_t get_deaths() const;

			/** @brief Returns whether the player is jailed */
			bool get_isJailed() const;
			/** @brief Returns whether the player is a zombie */
			bool get_isZombie() const;
			/** @brief Returns the player's remaining lives in last-rabbit-standing mode */
			std::int32_t get_lrsLives() const;
			/** @brief Returns the number of players this player has roasted */
			std::int32_t get_roasts() const;
			/** @brief Returns the number of laps the player has completed */
			std::int32_t get_laps() const;
			/** @brief Returns the elapsed time of the current lap */
			std::int32_t get_lapTimeCurrent() const;
			/** @brief Returns the recorded time of the lap at the given index */
			std::int32_t get_lapTimes(std::uint32_t index) const;
			/** @brief Returns the player's best lap time */
			std::int32_t get_lapTimeBest() const;
			/** @brief Returns whether the player is a server administrator */
			bool get_isAdmin() const;
			/** @brief Returns whether the player holds the given privilege */
			bool hasPrivilege(const String& privilege, std::uint32_t moduleID) const;

			/** @brief Returns whether the player collides with the given object */
			bool doesCollide(const jjOBJ* object, bool always) const;
			/** @brief Returns the force with which the player would hit the given object */
			std::int32_t getObjectHitForce(const jjOBJ* target) const;
			/** @brief Handles the player hitting the target object */
			bool objectHit(jjOBJ* target, std::int32_t force, std::uint32_t playerHandling);
			/** @brief Returns whether the given player is an enemy of this player */
			bool isEnemy(const jjPLAYER* victim) const;

			/** @brief The player's current character */
			std::uint32_t charCurr = 0;
			/** @brief Current animation index */
			std::uint16_t curAnim = 0;
			/** @brief Current sprite frame index */
			std::uint32_t curFrame = 0;
			/** @brief Current frame id within the animation */
			std::uint8_t frameID = 0;

			/** @{ @name Extended: the jjAnimations/jjAnimFrames numbers of what the player shows, read when asked */
			/** @brief Extended: the player's jjPLAYERDRAW as JJ2+ hands it to onPlayerDraw() (measured, st166/st167), read
			 *	through the same properties a script sees, as Rust's `player_draw_defaults()` */
			void FillDraw(struct jjPLAYERDRAW& d);
			/** @brief Extended: ticks left of the morphing explosions (36 after a morph with the effect, see
			 *	@ref LevelScriptLoader::SpawnMorphExplosions()) */
			std::int32_t MorphLeft = 0;

			/** @brief Extended: the way the player faces, and setting it turns the player (as JJ2+ does) */
			std::int8_t get_direction() const;
			std::int8_t set_direction(std::int8_t value);

			void MorphEffect(std::uint32_t before, bool morphEffect);

			std::uint32_t get_setID() const;
			std::uint16_t get_curAnim() const;
			std::uint32_t get_curFrame() const;
			std::uint8_t get_frameID() const;
			/** @} */

		private:
			mutable std::uint16_t _shownAnim = 0;
			mutable std::uint8_t _shownFrame = 0;
			LevelScriptLoader* _levelScriptLoader;
			Actors::Player* _player;

			void* _timerCallback;
		public:
			/** @brief Keeps the timer's callback, with a reference of its own (Extended) */
			void SetTimerCallback(asIScriptFunction* func);
		private:
			std::uint32_t _timerState;
			float _timerLeft;
			bool _timerPersists;

			bool _backingStoreDirty = false;

			void SyncPropertiesToBackingStore();
			void SyncPropertiesFromBackingStore();
		};

		/**
		 * @brief Settings for a weapon type
		 *
		 * Holds the tunable parameters of one of the game's weapon slots: ammo limits and multipliers, firing style and
		 * spread, what the weapon is replaced by (shield, bubbles) and where its ammo comes from (crates, birds), and
		 * whether it and its powered-up form are allowed. Indexed by weapon type and edited from script.
		 */
		class jjWEAPON
		{
		public:
			/** @brief Whether the weapon has infinite ammo */
			bool infinite;
			/** @brief Whether the weapon's ammo replenishes over time */
			bool replenishes;
			/** @brief Whether the weapon is replaced by a shield pickup */
			bool replacedByShield;
			/** @brief Whether the weapon is replaced by bubbles underwater */
			bool replacedByBubbles;
			/** @brief Whether ammo for the weapon comes from gun crates */
			bool comesFromGunCrates;
			/** @brief Whether the weapon aims gradually */
			bool gradualAim;
			/** @brief Ammo multiplier applied to pickups */
			int multiplier;
			/** @brief Maximum ammo the player can carry */
			int maximum;
			/** @brief Gems lost when firing the weapon */
			int gemsLost;
			/** @brief Gems lost when firing the powered-up weapon */
			int gemsLostPowerup;
			/** @brief Firing style of the weapon */
			std::int8_t style;
			/** @brief Spread pattern of the weapon's bullets */
			int spread;
			/** @brief Whether the weapon uses its default firing sound */
			bool defaultSample;
			/** @brief Whether the weapon is allowed */
			bool allowed;
			/** @brief Whether the powered-up weapon is allowed */
			bool allowedPowerup;
			/** @brief Whether ammo for the weapon comes from birds */
			bool comesFromBirds;
			/** @brief Whether ammo for the powered-up weapon comes from birds */
			bool comesFromBirdsPowerup;
		};

		/** @brief Movement and ability settings for a playable character */
		class jjCHARACTER
		{
		public:
			/** @brief Air-jump ability */
			int airJump;
			/** @brief Ground-jump ability */
			int groundJump;
			/** @brief Maximum number of double jumps */
			int doubleJumpCountMax;
			/** @brief Horizontal speed of a double jump */
			float doubleJumpXSpeed;
			/** @brief Vertical speed of a double jump */
			float doubleJumpYSpeed;
			/** @brief Maximum helicopter (copter) duration */
			int helicopterDurationMax;
			/** @brief Horizontal helicopter (copter) speed */
			float helicopterXSpeed;
			/** @brief Vertical helicopter (copter) speed */
			float helicopterYSpeed;
			/** @brief Whether the character can hurt enemies on contact */
			bool canHurt;
			/** @brief Whether the character can run */
			bool canRun;
			/** @brief Whether the character cycles through morph boxes */
			bool morphBoxCycle;
		};

		class jjLAYER;

		/**
		 * @brief A rectangular buffer of palette-indexed pixels
		 *
		 * Reference-counted, editable image of 8-bit palette indices that scripts read and write per pixel. It can be
		 * built from a tile, an animation frame, a texture, a region of a tile layer, an image file or a blank size,
		 * and saved back into a tile, an animation frame or an image file. The bridge for procedural graphics editing.
		 */
		class jjPIXELMAP
		{
		public:
			/** @brief Creates a new instance */
			jjPIXELMAP();
			~jjPIXELMAP();

			/** @brief Returns a new instance built from a single tile */
			static jjPIXELMAP* CreateFromTile(std::uint16_t tileID);
			/** @brief Returns a new instance of the given size */
			static jjPIXELMAP* CreateFromSize(std::uint32_t width, std::uint32_t height);
			/** @brief Returns a new instance built from an animation frame */
			static jjPIXELMAP* CreateFromFrame(const jjANIMFRAME* animFrame);
			/** @brief Returns a new instance built from a region of a tile layer */
			static jjPIXELMAP* CreateFromLayer(std::uint32_t left, std::uint32_t top, std::uint32_t width, std::uint32_t height, std::uint32_t layer);
			/** @brief Returns a new instance built from a region of the given layer */
			static jjPIXELMAP* CreateFromLayerObject(std::uint32_t left, std::uint32_t top, std::uint32_t width, std::uint32_t height, const jjLAYER* layer);
			/** @brief Returns a new instance built from a texture */
			static jjPIXELMAP* CreateFromTexture(std::uint32_t animFrame);
			/** @brief Returns a new instance built from an image file, mapped onto the given palette */
			static jjPIXELMAP* CreateFromFilename(const String& filename, const jjPAL* palette, std::uint8_t threshold);

			/** @brief Increments the reference count */
			void AddRef();
			/** @brief Decrements the reference count */
			void Release();

			jjPIXELMAP& operator=(const jjPIXELMAP& o);

			// Extended: registered as "uint8& opIndex", so it must return an address the script may write to
			std::uint8_t& GetPixel(std::uint32_t x, std::uint32_t y);
			/** @brief Returns all pixels, row by row */
			const std::uint8_t* GetPixels() const { return _pixels.data(); }

			/** @brief Width in pixels */
			std::uint32_t width = 0;
			/** @brief Height in pixels */
			std::uint32_t height = 0;

			// Extended: as in JJ2+ 6.6d; arguments that make no sense leave the map as it is
			/** @brief Keeps only the given rectangle */
			jjPIXELMAP& crop(std::uint32_t left, std::uint32_t top, std::uint32_t newWidth, std::uint32_t newHeight);
			/** @brief Extends (or crops, if negative) each edge */
			jjPIXELMAP& addBorders(std::int32_t left, std::int32_t top, std::int32_t right, std::int32_t bottom, std::uint8_t color);
			/** @brief Mirrors the map */
			jjPIXELMAP& flip(std::int32_t direction);
			/** @brief Rotates the map 90 degrees clockwise */
			jjPIXELMAP& rotate();
			/** @brief Replaces every color by its entry in the mapping */
			jjPIXELMAP& recolor(const CScriptArray& mapping);
			/** @brief Scales the map to the given size without smoothing */
			jjPIXELMAP& resize(std::uint32_t newWidth, std::uint32_t newHeight);
			/** @brief Removes the edges that hold nothing but the given color */
			jjPIXELMAP& trim(std::uint8_t color);
			/** @brief Same as @ref trim(), and tells how much was removed from each edge */
			jjPIXELMAP& trimOut(std::uint32_t& left, std::uint32_t& top, std::uint32_t& right, std::uint32_t& bottom, std::uint8_t color);
			/** @brief Uses the map as the texture of a layer */
			bool saveToTexture(jjLAYER* layer) const;

			/** @brief Saves the pixel map into a tile */
			bool saveToTile(std::uint16_t tileID, bool hFlip) const;
			/** @brief Saves the pixel map into an animation frame */
			bool saveToFrame(jjANIMFRAME* frame) const;
			/** @brief Saves the pixel map to an image file using the given palette */
			bool saveToFile(const String& filename, const jjPAL& palette) const;
			bool saveToFileAs(const String& filename, std::int32_t format, const jjPAL& palette) const;

		private:
			std::int32_t _refCount;
			std::uint8_t _dummyPixel = 0;
			SmallVector<std::uint8_t, 0> _pixels;

			void SetSize(std::uint32_t newWidth, std::uint32_t newHeight);
		};

		/** @brief A rectangular collision mask of solid/empty pixels */
		class jjMASKMAP
		{
		public:
			/** @brief Creates a new instance */
			jjMASKMAP();
			~jjMASKMAP();

			/** @brief Returns a new instance filled entirely solid or empty */
			static jjMASKMAP* CreateFromBool(bool filled);
			/** @brief Returns a new instance built from a tile's collision mask */
			static jjMASKMAP* CreateFromTile(std::uint16_t tileID);

			/** @brief Increments the reference count */
			void AddRef();
			/** @brief Decrements the reference count */
			void Release();

			jjMASKMAP& operator=(const jjMASKMAP& o);

			// Extended: registered as "bool& opIndex", so it must return an address the script may write to
			bool& GetPixel(std::uint32_t x, std::uint32_t y);

			/** @brief Saves the mask into a tile's collision mask */
			bool save(std::uint16_t tileID, bool hFlip) const;

		private:
			std::int32_t _refCount;
			bool _dummyPixel = false;
			bool _mask[32 * 32] = {};
		};

		/**
			@brief Settings of a textured layer (Extended)

			As JJ2+ 6.6d, every style shares one block: `jjLAYER::warpHorizon`, `tunnel`, `cylinder`, `menu`, `tileMenu`, `wave`
			and `reflection` are views of the same bytes, so writing `wave.amplitudeX` also changes `cylinder.fadePositionX`.
		*/
		struct jjLayerTextureParams
		{
			/** @brief `fadePositionX`, `pivotX` or `amplitudeX` */
			float x = 0.5f;
			/** @brief `fadePositionY`, `pivotY`, `top` or `amplitudeY` */
			float y = 0.5f;
			/** @brief Fade color red, `palrow16`, `tintOpacity` or `wavelengthX` */
			std::uint8_t red = 0;
			/** @brief Fade color green, `palrow32`, `distance` or `wavelengthY` */
			std::uint8_t green = 0;
			/** @brief Fade color blue, `palrow256`, `distortion` or `waveSpeed` */
			std::uint8_t blue = 0;
			/** @brief `stars`, `spiral`, `halfSize`, `lightToDark`, `fullSize`, `blur` or `distortionAngle` */
			bool option = false;
			/** @brief `fade` (not zero) or `tintColor` */
			std::uint8_t fade = 192;

			jjPALCOLOR getFadeColor() const {
				jjPALCOLOR color;
				color.red = red; color.green = green; color.blue = blue;
				return color;
			}
			void setFadeColor(jjPALCOLOR color) {
				red = color.red; green = color.green; blue = color.blue;
			}
		};

		/**
		 * @brief A tilemap layer of the level
		 *
		 * Reference-counted proxy for one of the level's parallax tile layers, mirroring the original JJ2+ `jjLAYER`.
		 * Exposes the layer's size, scrolling speeds and offsets, parallax/auto-speed and texture-background modes, and
		 * per-tile get/set access. The level loader keeps one proxy per engine layer and pushes writable fields back
		 * each frame (see @ref LevelScriptLoader::GetLayerProxy); reached from script via `jjLayers`.
		 */
		class jjLAYER
		{
		public:
			/** @brief Returns the engine's layer it stands for, or -1 (Extended) */
			std::int32_t GetLayerIndex() const { return _layerIndex; }
			/** @brief Creates a new instance */
			jjLAYER();
			~jjLAYER();

			/** @brief Returns a new layer of the given size */
			static jjLAYER* CreateFromSize(std::uint32_t width, std::uint32_t height);
			/** @brief Returns a new layer copied from another */
			static jjLAYER* CreateCopy(jjLAYER* other);

			/** @brief Increments the reference count */
			void AddRef();
			/** @brief Decrements the reference count */
			void Release();

			jjLAYER& operator=(const jjLAYER& o);

			/** @brief Returns the level layer at the specified index */
			static jjLAYER* get_jjLayers(int32_t index);

			/** @brief Layer width in tiles */
			std::int32_t width = 0;
			/** @brief Actual (untruncated) layer width in tiles */
			std::int32_t widthReal = 0;
			/** @brief Layer width rounded up for tiling */
			std::int32_t widthRounded = 0;
			/** @brief Layer height in tiles */
			std::int32_t height = 0;
			/** @brief Horizontal parallax scrolling speed */
			float xSpeed = 0;
			/** @brief Vertical parallax scrolling speed */
			float ySpeed = 0;
			/** @brief Horizontal automatic scrolling speed */
			float xAutoSpeed = 0;
			/** @brief Vertical automatic scrolling speed */
			float yAutoSpeed = 0;
			/** @brief Horizontal scrolling offset */
			float xOffset = 0;
			/** @brief Vertical scrolling offset */
			float yOffset = 0;
			/** @brief Horizontal inner parallax speed */
			float xInnerSpeed = 0;
			/** @brief Vertical inner parallax speed */
			float yInnerSpeed = 0;
			/** @brief Horizontal inner automatic speed */
			float xInnerAutoSpeed = 0;
			/** @brief Vertical inner automatic speed */
			float yInnerAutoSpeed = 0;

			/** @brief Returns the sprite blend mode used by the layer */
			std::uint32_t get_spriteMode() const;
			/** @brief Sets the sprite blend mode used by the layer */
			std::uint32_t set_spriteMode(std::uint32_t value);
			/** @brief Returns the parameter for the layer's sprite blend mode */
			std::uint8_t get_spriteParam() const;
			/** @brief Sets the parameter for the layer's sprite blend mode */
			std::uint8_t set_spriteParam(std::uint8_t value);

			/** @brief Sets the horizontal scrolling speed, optionally as an auto-speed */
			void setXSpeed(float newspeed, bool newSpeedIsAnAutoSpeed) const;
			/** @brief Sets the vertical scrolling speed, optionally as an auto-speed */
			void setYSpeed(float newspeed, bool newSpeedIsAnAutoSpeed) const;
			/** @brief Returns the layer's horizontal position for the given player's camera */
			/** @brief The layer's position in a player's view, as the tile map draws it */
			Vector2f GetViewPosition(const jjPLAYER* play) const;
			float getXPosition(const jjPLAYER* play) const;
			/** @brief Returns the layer's vertical position for the given player's camera */
			float getYPosition(const jjPLAYER* play) const;

			/** @brief Returns the textured-background mode of the layer */
			std::int32_t GetTextureMode() const;
			/** @brief Sets the textured-background mode of the layer */
			void SetTextureMode(std::int32_t value);
			/** @brief Returns the texture used by the layer */
			std::int32_t GetTexture() const;
			/** @brief Sets the texture used by the layer */
			void SetTexture(std::int32_t value);
			/** @brief Marks the layer as drawing a picture of its own, `TEXTURE::CUSTOM` (Extended) */
			void SetCustomTexture() { _texture = CustomTexture; }

			/** @brief What `texture` reads after `jjPIXELMAP::makeTexture()`: `TEXTURE::CUSTOM` (-1) as JJ2+ stores it, in a byte */
			static constexpr std::int32_t CustomTexture = 255;
			/** @brief The last texture a script can choose (`TEXTURE::DESOLATION`) */
			static constexpr std::int32_t LastTexture = 15;

			/** @brief Rotation angle of the layer */
			std::int32_t rotationAngle = 0;
			/** @brief Radius multiplier applied when rotating the layer */
			std::int32_t rotationRadiusMultiplier = 0;
			/** @brief Whether the layer tiles vertically */
			bool tileHeight = false;
			/** @brief Whether the layer tiles horizontally */
			bool tileWidth = false;
			/** @brief Whether the layer's visible region is limited */
			bool limitVisibleRegion = false;
			/** @brief Whether the layer has a tile map */
			bool hasTileMap = false;
			/** @brief Whether the layer contains any tiles */
			bool hasTiles = false;

			/** @brief Returns the layer with this name in the MLLE data, or `nullptr` (Extended) */
			static jjLAYER* GetMlleLayer(const String& name);
			/** @brief Returns the draw order of all layers */
			static CScriptArray* jjLayerOrderGet();
			/** @brief Sets the draw order of all layers */
			static bool jjLayerOrderSet(const CScriptArray& order);
			/** @brief Loads the given layers from another level file */
			static CScriptArray* jjLayersFromLevel(const String& filename, const CScriptArray& layerIDs, int32_t tileIDAdjustmentFactor);
			/** @brief Imports tiles from another tileset into the current one */
			static bool jjTilesFromTileset(const String& filename, std::uint32_t firstTileID, std::uint32_t tileCount, const CScriptArray* paletteColorMapping);

			/** @brief Returns the tile at the given tile coordinates */
			std::uint16_t tileGet(int xTile, int yTile);
			/** @brief Sets the tile at the given tile coordinates */
			std::uint16_t tileSet(int xTile, int yTile, std::uint16_t newTile);
			/** @brief Marks a rectangular tile area as runtime-settable */
			void generateSettableTileArea(int xTile, int yTile, int width, int height);
			/** @brief Marks the whole layer as runtime-settable */
			void generateSettableTileAreaAll();

			/** @brief Returns whether the pixel is masked (Extended) */
			bool maskedPixel(std::int32_t xPixel, std::int32_t yPixel) const;
			/** @brief Returns whether any pixel of the line is masked */
			bool maskedHLine(std::int32_t xPixel, std::int32_t lineLength, std::int32_t yPixel) const;
			/** @brief Returns whether any pixel of the column is masked */
			bool maskedVLine(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength) const;
			/** @brief Returns the distance of the first masked pixel of the column */
			std::int32_t maskedTopVLine(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength) const;

			// Extended: how a textured layer is drawn, with the defaults of JJ2+ 6.6d. Kept for the script, not drawn yet.
			/** @brief Where the texture is drawn */
			std::int32_t textureSurface = 0;
			/** @brief Settings of every texture style, shared as in JJ2+ */
			jjLayerTextureParams textureParams;

			/** @brief Horizontal speed mode of the layer */
			std::int32_t SpeedModeX = 0;
			/** @brief Vertical speed mode of the layer */
			std::int32_t SpeedModeY = 0;

		private:
			std::int32_t _refCount;
			// The engine tile-map layer this proxy is bound to (-1 = a standalone layer not part of the level). The loader
			// caches one proxy per level layer and pushes the writable fields into the engine each frame (see SyncLayerProperties).
			std::int32_t _layerIndex = -1;
			std::uint32_t _spriteMode = 0;
			std::uint8_t _spriteParam = 0;
			std::int32_t _textureStyle = 0;
			std::int32_t _texture = 0;
			// What the engine layer was last given, to tell what the script changed since: the engine moves the offsets
			// of layers with an automatic speed itself, and the converted level has other values for some properties
			struct SyncedAxis {
				std::int32_t Model = 0;
				float Speed = 0.0f, AutoSpeed = 0.0f, Offset = 0.0f;
			};
			struct {
				SyncedAxis X, Y;
				std::uint32_t SpriteMode = 0;
				std::uint8_t SpriteParam = 0;
			} _synced;
			// What the conversion added to the offsets
			float _baseOffsetX = 0.0f;
			float _baseOffsetY = 0.0f;

			void RememberSynced() {
				_synced.X = { SpeedModeX, xSpeed, xAutoSpeed, xOffset };
				_synced.Y = { SpeedModeY, ySpeed, yAutoSpeed, yOffset };
				_synced.SpriteMode = _spriteMode;
				_synced.SpriteParam = _spriteParam;
			}

			friend class Jazz2::Scripting::LevelScriptLoader;
		};

		/** @brief Controls which parts of a player are drawn and how */
		struct jjPLAYERDRAW
		{
			/** @brief Whether the player's name is drawn */
			bool name;
			/** @brief Whether the player's sprite is drawn */
			bool sprite;
			/** @brief Whether the sugar rush effect is drawn */
			bool sugarRush;
			/** @brief Whether the gun muzzle flash is drawn */
			bool gunFlash;
			/** @brief Whether the invincibility effect is drawn */
			bool invincibility;
			/** @brief Whether the motion trail is drawn */
			bool trail;
			/** @brief Whether morphing explosions are drawn */
			bool morphingExplosions;
			/** @brief Whether the airboard bouncing motion is drawn */
			bool airboardBouncingMotion;
			/** @brief Whether the airboard puff effect is drawn */
			bool airboardPuff;
			/** @brief Sprite blend mode used to draw the player */
			std::int32_t spriteMode;
			/** @brief Parameter for the sprite blend mode */
			std::uint8_t spriteParam;
			/** @brief Light type emitted by the player */
			std::int32_t lightType;
			/** @brief Brightness of the light around the player */
			std::int8_t light;
			/** @brief Layer the player is drawn on */
			std::int32_t layer;
			/** @brief Current sprite frame index */
			std::uint32_t curFrame;
			/** @brief Rotation angle applied when drawing */
			std::int32_t angle;
			/** @brief Horizontal draw offset */
			float xOffset;
			/** @brief Vertical draw offset */
			float yOffset;
			/** @brief Horizontal draw scale */
			float xScale;
			/** @brief Vertical draw scale */
			float yScale;
			/** @brief Capture-the-flag flag state */
			std::int32_t flag;

			/** @brief Returns whether the given shield effect is drawn */
			bool get_shield(std::int32_t shield) const;
			/** @brief Sets whether the given shield effect is drawn */
			bool set_shield(std::int32_t shield, bool enable);
			/** @brief Returns the player this draw configuration belongs to */
			jjPLAYER* get_player() const;

			/** @brief Extended: the player it is for, and its shields as bits (see @ref jjPLAYER::FillDraw()) */
			jjPLAYER* Owner = nullptr;
			std::uint32_t Shields = 0;
			/** @brief Extended: ticks left of the player's speed trail (JJ2+ measured: on from a speed of 4, about 45 ticks after) */
			std::int32_t TrailLeft = 0;
		};

		enum waterInteraction_ {
			waterInteraction_POSITIONBASED = 0,
			waterInteraction_SWIM = 1,
			waterInteraction_LOWGRAVITY = 2
		};

		enum ws {
			wsNORMAL = 0,
			wsMISSILE = 1,
			wsPOPCORN = 2,
			wsCAPPED = 3,
		};

		enum wsp {
			wspNORMAL = 0,
			wspNORMALORDIRECTIONANDAIM = 5,
			wspDIRECTIONANDAIM = 4,
			wspDOUBLEORTRIPLE = 3,
			wspDOUBLE = 1,
			wspTRIPLE = 2,
			wspREFLECTSFASTFIRE = 8,
			wspNORMALORBBGUN = 7,
			wspBBGUN = 6
		};
	}

	using namespace Legacy;

	/** @brief Returns the level object at the given index */
	jjOBJ* get_jjObjects(std::int32_t index);
	/** @brief Returns the object preset for the given event id */
	jjOBJ* get_jjObjectPresets(std::int8_t id);

	/** @brief Spawns a tile-explosion particle effect at the given tile */
	void jjAddParticleTileExplosion(std::uint16_t xTile, std::uint16_t yTile, std::uint16_t tile, bool collapseSceneryStyle);
	/** @brief Spawns a pixel-explosion particle effect at the given position */
	void jjAddParticlePixelExplosion(float xPixel, float yPixel, int curFrame, int direction, int mode);

	/** @brief Returns the particle at the given index */
	jjPARTICLE* GetParticle(std::int32_t index);

	/** @brief Spawns and returns a new particle of the given type */
	jjPARTICLE* AddParticle(std::int32_t particleType);

	/** @brief Returns the total number of players */
	std::int32_t get_jjPlayerCount();
	/** @brief Returns the number of local players */
	std::int32_t get_jjLocalPlayerCount();

	/** @brief Returns the primary local player */
	jjPLAYER* get_jjP();
	/** @brief Returns the player at the given index */
	jjPLAYER* get_jjPlayers(std::uint8_t index);
	/** @brief Returns the local player at the given index */
	jjPLAYER* get_jjLocalPlayers(std::uint8_t index);

	// Extended
	jjPLAYER* get_bottomFeeder();
	jjPLAYER* get_tokenOwner();
	std::uint32_t jjCRC32(const jjSTREAM& input, std::uint32_t crc);
	bool jjZlibCompress(const jjSTREAM& input, jjSTREAM& output);
	bool jjZlibUncompress(const jjSTREAM& input, jjSTREAM& output, std::uint32_t size);
	bool closeToFloat(float a, float b, float epsilon);
	bool closeToDouble(double a, double b, double epsilon);
	void setSpriteModeMapping(std::uint8_t index, const CScriptArray& indexMapping, const jjPAL& rgbMapping);
	void setSpriteModeMappingDynamic(std::uint8_t index, const CScriptArray& indexMapping);
	bool isSpriteModeMappingUsed(std::uint8_t index);
	std::int32_t firstFreeSpriteModeMapping();
	CScriptArray* getSpriteModeIndexMapping(std::uint8_t index);
	jjPAL* getSpriteModeColorMapping(std::uint8_t index);

	/** @brief Returns the weapon section of the level's MLLE data (empty if there is none) */
	jjSTREAM* mlleWeaponData();
	/** @brief Reapplies the MLLE-defined palette */
	void mlleReapplyPalette();
	/** @brief Spawns MLLE off-grid objects */
	void mlleSpawnOffgrids();
	/** @brief Spawns MLLE off-grid objects for the local player */
	void mlleSpawnOffgridsLocal();

	/** @brief Returns the sine of the given table angle */
	float get_sinTable(std::uint32_t angle);
	/** @brief Returns the cosine of the given table angle */
	float get_cosTable(std::uint32_t angle);
	/** @brief Returns a random 32-bit word */
	std::uint32_t RandWord32();
	/** @brief Returns the current Unix time in seconds */
	std::uint64_t unixTimeSec();
	/** @brief Returns the current Unix time in milliseconds */
	std::uint64_t unixTimeMs();

	/** @brief Returns whether the given regular expression is valid */
	bool jjRegexIsValid(const String& expression);
	/** @brief Returns whether the text fully matches the regular expression */
	bool jjRegexMatch(const String& text, const String& expression, bool ignoreCase);
	/** @brief Returns whether the text fully matches the regular expression, outputting captured groups */
	bool jjRegexMatchWithResults(const String& text, const String& expression, CScriptArray& results, bool ignoreCase);
	/** @brief Returns whether the regular expression is found anywhere in the text */
	bool jjRegexSearch(const String& text, const String& expression, bool ignoreCase);
	/** @brief Returns whether the regular expression is found anywhere in the text, outputting captured groups */
	bool jjRegexSearchWithResults(const String& text, const String& expression, CScriptArray& results, bool ignoreCase);
	/** @brief Returns the text with regular expression matches replaced */
	String jjRegexReplace(const String& text, const String& expression, const String& replacement, bool ignoreCase);

	/** @brief Returns the current frames per second */
	std::int32_t GetFPS();

	/** @brief Returns whether the local player is a server administrator */
	bool isAdmin();

	/** @brief Returns the file name of the current level */
	String getLevelFileName();
	/** @brief Returns the display name of the current level */
	String getCurrLevelName();
	/** @brief Sets the display name of the current level */
	void setCurrLevelName(const String& in);
	/** @brief Returns the file name of the current tileset */
	String get_jjTilesetFileName();

	/** @brief Returns the current game state */
	std::int32_t get_gameState();

	// TODO

	std::int32_t getBorderWidth();
	/** @brief Returns the height of the screen border */
	std::int32_t getBorderHeight();
	/** @brief Returns whether split-screen is forced */
	bool getSplitscreenType();
	/** @brief Sets whether split-screen is forced */
	bool setSplitscreenType(bool value);

	// TODO

	std::int32_t get_teamScore(std::int32_t color);
	/** @brief Returns the maximum player health */
	std::int32_t GetMaxHealth();
	/** @brief Returns the starting player health */
	std::int32_t GetStartHealth();

	// TODO

	void jjSetDarknessColor(jjPALCOLOR color);
	/** @brief Sets the fade color from red, green and blue components */
	void jjSetFadeColors(std::uint8_t red, std::uint8_t green, std::uint8_t blue);
	/** @brief Sets the fade color from a palette index */
	void jjSetFadeColorsFromPalette(std::uint8_t paletteColorID);
	/** @brief Sets the fade color from a palette color */
	void jjSetFadeColorsFromPalcolor(jjPALCOLOR color);
	/** @brief Returns the current fade color */
	jjPALCOLOR jjGetFadeColors();
	/** @brief Recomputes the textured background */
	void jjUpdateTexturedBG();
	/** @brief Returns the texture used by the textured background */
	std::int32_t get_jjTexturedBGTexture();
	/** @brief Sets the texture used by the textured background */
	std::int32_t set_jjTexturedBGTexture(std::int32_t texture);
	/** @brief Returns the textured background style */
	std::int32_t get_jjTexturedBGStyle();
	/** @brief Sets the textured background style */
	std::int32_t set_jjTexturedBGStyle(std::int32_t style);
	/** @brief Returns whether the textured background is used */
	bool get_jjTexturedBGUsed();
	/** @brief Sets whether the textured background is used */
	bool set_jjTexturedBGUsed(bool used);
	/** @brief Returns whether stars are drawn in the textured background */
	bool get_jjTexturedBGStars();
	/** @brief Sets whether stars are drawn in the textured background */
	bool set_jjTexturedBGStars(bool used);
	/** @brief Returns the horizontal fade position of the textured background */
	float get_jjTexturedBGFadePositionX();
	/** @brief Sets the horizontal fade position of the textured background */
	float set_jjTexturedBGFadePositionX(float value);
	/** @brief Returns the vertical fade position of the textured background */
	float get_jjTexturedBGFadePositionY();
	/** @brief Sets the vertical fade position of the textured background */
	float set_jjTexturedBGFadePositionY(float value);

	/** @brief Returns whether the given team is enabled */
	bool getEnabledTeam(std::uint8_t team);

	/** @brief Returns whether the given key is currently held down */
	/** @brief Returns the cursor's horizontal position */
	std::int32_t getCursorX();
	/** @brief Returns the cursor's vertical position */
	std::int32_t getCursorY();

	/** @brief Plays a sound sample at the given position */
	void playSample(float xPixel, float yPixel, std::int32_t sample, std::int32_t volume, std::int32_t frequency);
	/** @brief Plays a looped sound sample on a channel and returns the channel */
	std::int32_t playLoopedSample(float xPixel, float yPixel, std::int32_t sample, std::int32_t channel, std::int32_t volume, std::int32_t frequency);
	/** @brief Plays a sound sample with priority, ignoring position */
	void playPrioritySample(std::int32_t sample);
	/** @brief Returns whether the given sample is loaded */
	bool isSampleLoaded(std::int32_t sample);
	/** @brief Loads a sound sample from a file */
	bool loadSample(std::int32_t sample, const String& filename);

	/** @brief Returns whether layer 8 uses its own scrolling speeds */
	bool getUseLayer8Speeds();
	/** @brief Sets whether layer 8 uses its own scrolling speeds */
	bool setUseLayer8Speeds(bool value);

	/** @brief Returns the weapon settings at the given index */
	jjWEAPON* get_jjWEAPON(int index);

	/** @brief Returns the character settings at the given index */
	jjCHARACTER* get_jjCHARACTER(int index);

	/** @brief Returns the event id at the given tile coordinates */
	std::int32_t GetEvent(std::uint16_t tx, std::uint16_t ty);
	/** @brief Returns a field of the event at the given tile coordinates */
	std::int32_t GetEventParamWrapper(std::uint16_t tx, std::uint16_t ty, std::int32_t offset, std::int32_t length);
	/** @brief Sets the event id at the given tile coordinates */
	void SetEventByte(std::uint16_t tx, std::uint16_t ty, std::uint8_t newEventId);
	/** @brief Sets a field of the event at the given tile coordinates */
	void SetEventParam(std::uint16_t tx, std::uint16_t ty, int8_t offset, std::int8_t length, std::int32_t newValue);
	/** @brief Returns the collision type of the given tile */
	std::uint8_t GetTileType(std::uint16_t tile);
	/** @brief Sets the collision type of the given tile */
	std::uint8_t SetTileType(std::uint16_t tile, std::uint8_t value);

	// TODO

	std::uint16_t jjGetStaticTile(std::uint16_t tileID);
	/** @brief Returns the tile at the given coordinates on the given layer */
	std::uint16_t jjTileGet(std::uint8_t layer, std::int32_t xTile, std::int32_t yTile);
	/** @brief Sets the tile at the given coordinates on the given layer */
	std::uint16_t jjTileSet(std::uint8_t layer, std::int32_t xTile, std::int32_t yTile, std::uint16_t newTile);
	/** @brief Marks a rectangular tile area on the given layer as runtime-settable */
	void jjGenerateSettableTileArea(std::uint8_t layer, std::int32_t xTile, std::int32_t yTile, std::int32_t width, std::int32_t height);

	// TODO

	bool jjMaskedPixel(std::int32_t xPixel, std::int32_t yPixel);
	/** @brief Returns whether the given pixel is masked (solid) on the given layer */
	bool jjMaskedPixelLayer(std::int32_t xPixel, std::int32_t yPixel, std::uint8_t layer);
	/** @brief Returns whether any pixel along the horizontal line is masked (solid) */
	bool jjMaskedHLine(std::int32_t xPixel, std::int32_t lineLength, std::int32_t yPixel);
	/** @brief Returns whether any pixel along the horizontal line is masked (solid) on the given layer */
	bool jjMaskedHLineLayer(std::int32_t xPixel, std::int32_t lineLength, std::int32_t yPixel, std::uint8_t layer);
	/** @brief Returns whether any pixel along the vertical line is masked (solid) */
	bool jjMaskedVLine(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength);
	/** @brief Returns whether any pixel along the vertical line is masked (solid) on the given layer */
	bool jjMaskedVLineLayer(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength, std::uint8_t layer);
	/** @brief Returns whether the topmost pixel along the vertical line is masked (solid) */
	std::int32_t jjMaskedTopVLine(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength);
	/** @brief Returns whether the topmost pixel along the vertical line is masked (solid) on the given layer */
	std::int32_t jjMaskedTopVLineLayer(std::int32_t xPixel, std::int32_t yPixel, std::int32_t lineLength, std::uint8_t layer);

	// TODO

	void jjSetModPosition(std::int32_t order, std::int32_t row, bool reset);
	/** @brief Slides a music channel's volume to the given level over time */
	void jjSlideModChannelVolume(std::int32_t channel, float volume, std::int32_t milliseconds);
	/** @brief Returns the current music order */
	std::int32_t jjGetModOrder();
	/** @brief Returns the current music row */
	std::int32_t jjGetModRow();
	/** @brief Returns the current music tempo */
	std::int32_t jjGetModTempo();
	/** @brief Sets the music tempo */
	void jjSetModTempo(std::uint8_t speed);
	/** @brief Returns the current music speed */
	std::int32_t jjGetModSpeed();
	/** @brief Sets the music speed */
	void jjSetModSpeed(std::uint8_t speed);

	/** @brief Returns the custom animation set id at the given index */
	std::uint32_t getCustomSetID(std::uint8_t index);
}

#endif