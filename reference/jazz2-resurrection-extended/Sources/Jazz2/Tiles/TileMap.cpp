#include "TileMap.h"
#include "../Compatibility/JJ2OriginalData.h"
#include "../ContentResolver.h"
#include "../LevelHandler.h"
#include "../PreferencesCache.h"

#include <algorithm>

#include "../../nCine/tracy.h"
#include "../../nCine/Base/Random.h"
#include "../../nCine/Graphics/RenderQueue.h"
#include "../../nCine/Graphics/RenderResources.h"
#include "../../nCine/Graphics/Shader.h"
#include "../../Utilities/ShaderCompiler/RuntimeShader.h"

#include <Containers/GrowableArray.h>
#include <Containers/StringUtils.h>

namespace Jazz2::Tiles
{
	namespace
	{
		// The textured background ("Sky"/"Circle" layers) is a per-pixel procedural effect in GLSL. Its planar
		// variant is affine along every screen row, though, so the fixed-function tiers rebuild it out of
		// horizontal bands instead of a fragment shader - the shared geometry lives in
		// Shaders/Include/TexturedBackgroundWarp.inc, included by both consoles' fixed_function blocks. The
		// circular variant has no such structure, so it borrows the planar reconstruction rather than falling
		// back to a flat tilemap - much closer to the original than no warp at all.
		constexpr bool SupportsTexturedBackground = true;

		/**
			@brief Whether a level's tileset atlas is repacked around the tiles the level references

			A tileset describes everything its author drew; the levels measured reference 42% and 59% of theirs,
			and the rest sits in memory as texels nothing samples. Repacking costs a second read of the sheet at
			load time and gives back 592 KB on the largest of them - the difference, on a console with 8 MB of
			RDRAM in total, between a level that draws every sprite and one that starts refusing them.
			Only the Nintendo 64 takes that trade for now: the analysis cannot see a tile a script places at
			runtime (it draws blank there), and the platforms that can hold the whole sheet have no reason to
			risk it.
		*/
#if defined(DEATH_TARGET_N64)
		constexpr bool PruneAtlasToUsedTiles = true;
#else
		constexpr bool PruneAtlasToUsedTiles = false;
#endif
		constexpr bool SupportsTexturedBackgroundCircle = true;

#if defined(TILEMAP_USE_SINGLE_DRAW)
		// Interleaved per-vertex format of the tile-layer and debris meshes, shared with the lighting mesh:
		// position.xy, texcoords.uv, color.rgba
		constexpr std::uint32_t FloatsPerVertex = 8;

		// A quad is its four distinct corners plus six indices out of the pattern every quad mesh shares (see
		// RenderResources::GetQuadIndices()) - a third less vertex data to write and copy each frame than the
		// six-vertex form the same triangles need without indices, and a third fewer vertices for a
		// programmable backend to shade. The fixed-function tiers read the vertex stream themselves rather
		// than pulling it through the index buffer, so they resolve the indices in their own dispatch (see
		// `DispatchTileMesh()` in the GU, GX, PVR, GS, RDP and LegacyGL backends).
		constexpr std::uint32_t VerticesPerQuad = RenderResources::VerticesPerQuad;
		constexpr std::uint32_t FloatsPerQuad = VerticesPerQuad * FloatsPerVertex;
#endif

#if defined(DEATH_TARGET_DREAMCAST) || defined(DEATH_TARGET_N64) || defined(DEATH_TARGET_WII) || \
		defined(DEATH_TARGET_GAMECUBE) || defined(DEATH_TARGET_3DS) || defined(DEATH_TARGET_AMIGAOS)
		// Slots the render command pool keeps even when nothing needs them - roughly what one viewport of a level
		// asks for, so the common case never reallocates
		constexpr std::int32_t MinPooledRenderCommands = 32;
		// How long a pool has to stay below its peak before the slots above it are released again. A burst of
		// debris fades out over about 300 frames, so trimming sooner would only fight the effect still running.
		constexpr std::int32_t RenderCommandPoolTrimInterval = 600;
		// Capacity _debrisList keeps around, so the usual handful of particles never reallocates
		constexpr std::int32_t MinDebrisCapacity = 64;
		// Buffers the mesh vertex pool keeps around (one per drawn tile layer plus one per debris group, which a
		// level of eight layers with a burst running fits into), and the floats each of them keeps - 32 per
		// quad, so this holds a modest layer or burst without reallocating
		constexpr std::int32_t MinPooledMeshBuffers = 12;
		constexpr std::int32_t MinMeshBufferCapacity = 32 * 128;
#	if !defined(TILEMAP_USE_SINGLE_DRAW)
		// Absolute ceiling on the render command pool for the fallback path that rents one command per visible
		// particle (~840 bytes each on the Dreamcast). TileMap::MaxDebrisCount already bounds it for a single
		// viewport, but OnDraw() runs once per viewport and the count only resets at the end of the frame, so in
		// splitscreen the pool would grow with the number of players. Particles beyond this are not drawn.
		constexpr std::int32_t MaxPooledRenderCommands = 768;
#	endif
#else
		// Desktop targets have the memory for the effect at full detail, so nothing is bounded or trimmed
		constexpr std::int32_t MinPooledRenderCommands = 0;
		constexpr std::int32_t RenderCommandPoolTrimInterval = 0;
		constexpr std::int32_t MinDebrisCapacity = 0;
		constexpr std::int32_t MinPooledMeshBuffers = 0;
		constexpr std::int32_t MinMeshBufferCapacity = 0;
#	if !defined(TILEMAP_USE_SINGLE_DRAW)
		constexpr std::int32_t MaxPooledRenderCommands = 0;
#	endif
#endif
	}

	TileMap::TileMap(StringView tileSetPath, std::uint16_t captionTileId, bool applyPalette)
		: _owner(nullptr), _sprLayerIndex(-1), _pitType(PitType::FallForever), _hasRollbackCheckpoint(false),
			_renderCommandsCount(0), _renderCommandsPeak(0), _renderCommandsPeakAge(0), _collapsingTimer(0.0f),
			_animatedTilesOffset(0), _tileSetPath(tileSetPath), _captionTileId(captionTileId), _tilesOverridden(false),
			_triggerState(ValueInit, TriggerCount), _triggerStateForRollback(ValueInit, TriggerCount),
			_texturedBackgroundLayer(-1), _texturedBackgroundPass(this)
	{
		auto& tileSetPart = _tileSets.emplace_back();
		tileSetPart.Data = ContentResolver::Get().RequestTileSet(tileSetPath, captionTileId, applyPalette);
		DEATH_ASSERT(tileSetPart.Data != nullptr, ("Failed to load main tileset \"{}\"", tileSetPath), );
		
		tileSetPart.Offset = 0;
		tileSetPart.Count = tileSetPart.Data->TileCount;

		_renderCommands.reserve(128);
	}

	TileMap::~TileMap()
	{
		TracyPlot("TileMap Render Commands", 0LL);
#if defined(TILEMAP_USE_SINGLE_DRAW)
		TracyPlot("TileMap Mesh Commands", 0LL);
#endif
	}

	bool TileMap::IsValid() const
	{
		std::size_t count = _tileSets.size();
		if (count == 0) {
			return false;
		}

		for (std::size_t i = 0; i < count; i++) {
			if (_tileSets[i].Data == nullptr) {
				return false;
			}
		}

		return true;
	}

	void TileMap::SetOwner(ITileMapOwner* owner)
	{
		_owner = owner;
	}

	Vector2i TileMap::GetSize() const
	{
		if (_sprLayerIndex == -1) {
			return {};
		}

		return _layers[_sprLayerIndex].LayoutSize;
	}

	Vector2i TileMap::GetLevelBounds() const
	{
		if (_sprLayerIndex == -1) {
			return {};
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		return Vector2i(layoutSize.X * TileSet::DefaultTileSize, layoutSize.Y * TileSet::DefaultTileSize);
	}

	PitType TileMap::GetPitType() const
	{
		return _pitType;
	}

	void TileMap::SetPitType(PitType value)
	{
		_pitType = value;
	}

	void TileMap::OnUpdate(float timeMult)
	{
		ZoneScopedC(0xA09359);

		// Update animated tiles
		for (auto& animTile : _animatedTiles) {
			if (animTile.FrameDuration <= 0.0f || animTile.Tiles.size() < 2) {
				continue;
			}

			animTile.FramesLeft -= timeMult;
			while (animTile.FramesLeft <= 0.0f) {
				if (animTile.Forwards) {
					if (animTile.CurrentTileIdx == animTile.Tiles.size() - 1) {
						if (animTile.IsPingPong) {
							animTile.Forwards = false;
							animTile.FramesLeft += (animTile.FrameDuration * (1 + animTile.PingPongDelay));
						} else {
							animTile.CurrentTileIdx = 0;
							std::int32_t delayFrames = 1 + animTile.Delay;
							if (animTile.DelayJitter > 0) {
								delayFrames += Random().Next(0, animTile.DelayJitter + 1);
							}
							animTile.FramesLeft += animTile.FrameDuration * delayFrames;
						}
					} else {
						animTile.CurrentTileIdx++;
						animTile.FramesLeft += animTile.FrameDuration;
					}
				} else {
					if (animTile.CurrentTileIdx == 0) {
						// Reverse only occurs on ping pong mode so no need to check for that here
						animTile.Forwards = true;
						std::int32_t delayFrames = 1 + animTile.Delay;
						if (animTile.DelayJitter > 0) {
							delayFrames += Random().Next(0, animTile.DelayJitter + 1);
						}
						animTile.FramesLeft += animTile.FrameDuration * delayFrames;
					} else {
						animTile.CurrentTileIdx--;
						animTile.FramesLeft += animTile.FrameDuration;
					}
				}
			}
		}

		// Update layer scrolling
		for (auto& layer : _layers) {
			if (layer.Description.SpeedModelX != LayerSpeedModel::SpeedMultipliers && std::abs(layer.Description.AutoSpeedX) > 0) {
				layer.Description.OffsetX += layer.Description.AutoSpeedX * timeMult;
				layer.AutoScrolled.X += layer.Description.AutoSpeedX * timeMult;
				if (layer.Description.RepeatX) {
					if (layer.Description.AutoSpeedX > 0) {
						while (layer.Description.OffsetX > (layer.LayoutSize.X * 32)) {
							layer.Description.OffsetX -= (layer.LayoutSize.X * 32);
							layer.AutoScrolled.X -= (layer.LayoutSize.X * 32);
						}
					} else {
						while (layer.Description.OffsetX < 0) {
							layer.Description.OffsetX += (layer.LayoutSize.X * 32);
							layer.AutoScrolled.X += (layer.LayoutSize.X * 32);
						}
					}
				}
			}
			if (layer.Description.SpeedModelY != LayerSpeedModel::SpeedMultipliers && std::abs(layer.Description.AutoSpeedY) > 0) {
				layer.Description.OffsetY += layer.Description.AutoSpeedY * timeMult;
				layer.AutoScrolled.Y += layer.Description.AutoSpeedY * timeMult;
				if (layer.Description.RepeatY) {
					if (layer.Description.AutoSpeedY > 0) {
						while (layer.Description.OffsetY > (layer.LayoutSize.Y * 32)) {
							layer.Description.OffsetY -= (layer.LayoutSize.Y * 32);
							layer.AutoScrolled.Y -= (layer.LayoutSize.Y * 32);
						}
					} else {
						while (layer.Description.OffsetY < 0) {
							layer.Description.OffsetY += (layer.LayoutSize.Y * 32);
							layer.AutoScrolled.Y += (layer.LayoutSize.Y * 32);
						}
					}
				}
			}
		}

		AdvanceCollapsingTileTimers(timeMult);
		UpdateDebris(timeMult);
	}

	void TileMap::OnEndFrame()
	{
		if (RenderCommandPoolTrimInterval > 0) {
			// A pool only ever grew to its high-water mark, so one level with many unmeshable layers - or, on the
			// fallback path, a single burst of debris - pinned a few hundred kilobytes for the rest of the level.
			// Hand the slots above the recent peak back once the peak is long over; they are recreated on demand.
			if (_renderCommandsPeak < _renderCommandsCount) {
				_renderCommandsPeak = _renderCommandsCount;
			}
#if defined(TILEMAP_USE_SINGLE_DRAW)
			if (_meshVerticesPeak < _meshVerticesCount) {
				_meshVerticesPeak = _meshVerticesCount;
			}
#endif
			_renderCommandsPeakAge++;
			if (_renderCommandsPeakAge >= RenderCommandPoolTrimInterval) {
				std::size_t target = (std::size_t)std::max(_renderCommandsPeak, MinPooledRenderCommands);
				if (_renderCommands.size() > target) {
					// Destroying the owning pointers is what actually frees the commands; the slot array itself is
					// four bytes per slot and stays at its high-water mark, as shrinking it would have to relocate
					// the surviving `unique_ptr`s bitwise
					_renderCommands.pop_back_n(_renderCommands.size() - target);
					// Kept in sync with the pool, the cached pointers of the surviving slots stay valid because
					// only the tail is dropped (and a slot recreated later is refreshed as a fresh one anyway)
					if (_renderCommandUniforms.size() > target) {
						_renderCommandUniforms.pop_back_n(_renderCommandUniforms.size() - target);
						_renderCommandUniforms.shrink(target);
					}
				}
#if defined(TILEMAP_USE_SINGLE_DRAW)
				// Aggregating moved what a burst costs from the command pool into these vertex buffers - 192 bytes
				// per particle per viewport that sees it - so they are trimmed the same way. A buffer above the
				// peak is dropped whole, which is what frees the floats; the slot array is left at its high-water
				// mark because shrinking it reallocates bitwise, and a relocated buffer that never allocated
				// would be left believing the inline storage it no longer sits in is a heap block of its own.
				// The buffers still in use only give back capacity they have grown far past, as the layer or
				// group they serve asks for about the same size every frame.
				std::size_t bufferTarget = (std::size_t)std::max(_meshVerticesPeak, MinPooledMeshBuffers);
				if (_meshVertices.size() > bufferTarget) {
					_meshVertices.pop_back_n(_meshVertices.size() - bufferTarget);
				}
				for (auto& buffer : _meshVertices) {
					if (buffer.capacity() > (std::size_t)MinMeshBufferCapacity && buffer.size() * 4 < buffer.capacity()) {
						buffer.shrink(std::max(buffer.size() * 2, (std::size_t)MinMeshBufferCapacity));
					}
				}
				_meshVerticesPeak = 0;
#endif
				_renderCommandsPeak = 0;
				_renderCommandsPeakAge = 0;
			}

			// Same for the particle storage itself: 100 bytes per particle stayed reserved for the level's lifetime
			if (_debrisList.capacity() > (std::size_t)MinDebrisCapacity && _debrisList.size() * 4 < _debrisList.capacity()) {
				_debrisList.shrink(std::max(_debrisList.size() * 2, (std::size_t)MinDebrisCapacity));
			}
		}

		// The command cache must be reset every frame,
		// OnDraw() is called multiple times if multiple viewports are active
		_renderCommandsCount = 0;
#if defined(TILEMAP_USE_SINGLE_DRAW)
		_meshVerticesCount = 0;
		_meshCommandCount = 0;
#endif
	}

	bool TileMap::OnDraw(RenderQueue& renderQueue)
	{
		ZoneScopedC(0xA09359);

		const Viewport* viewport = RenderResources::GetCurrentViewport();
		Rectf cullingRect = viewport->GetCullingRect();
		Vector2f viewCenter = cullingRect.Center();

		for (auto& layer : _layers) {
			DrawLayer(renderQueue, layer, cullingRect, viewCenter);
		}

		if (_sprLayerIndex != -1) {
			auto& spriteLayer = _layers[_sprLayerIndex];
			// Render black bars if layout width is smaller than viewport width
			if (spriteLayer.LayoutSize.X * TileSet::DefaultTileSize < cullingRect.W) {
				std::int32_t w = (cullingRect.W - (spriteLayer.LayoutSize.X * TileSet::DefaultTileSize)) / 2;

				// Left
				{
					auto command = RentRenderCommand(LayerRendererType::Solid);
					command->SetType(RenderCommand::Type::TileMap);

					auto instanceBlock = command->GetInstanceBlock();
					instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue(w, cullingRect.H);
					instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatValue(0.0f, 0.0f, 0.0f, 1.0f);

					command->SetTransformation(Matrix4x4f::Translation(cullingRect.X, cullingRect.Y, 0.0f));
					command->SetLayer(spriteLayer.Description.Depth);

					renderQueue.AddCommand(command);
				}
				// Right
				{
					auto command = RentRenderCommand(LayerRendererType::Solid);
					command->SetType(RenderCommand::Type::TileMap);

					auto instanceBlock = command->GetInstanceBlock();
					instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue(w, cullingRect.H);
					instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatValue(0.0f, 0.0f, 0.0f, 1.0f);

					command->SetTransformation(Matrix4x4f::Translation(cullingRect.X + cullingRect.W - w, cullingRect.Y, 0.0f));
					command->SetLayer(spriteLayer.Description.Depth);

					renderQueue.AddCommand(command);
				}
			}
		}

		DrawDebris(renderQueue);

		// Counts only the per-tile/per-particle commands, which the mesh path leaves to the unmeshable layers -
		// the aggregated tile layers and debris groups are the second plot
		TracyPlot("TileMap Render Commands", static_cast<std::int64_t>(_renderCommandsCount));
#if defined(TILEMAP_USE_SINGLE_DRAW)
		TracyPlot("TileMap Mesh Commands", static_cast<std::int64_t>(_meshCommandCount));
#endif

		return true;
	}

	bool TileMap::IsTileEmpty(std::int32_t tx, std::int32_t ty)
	{
		if (_sprLayerIndex == -1) {
			return true;
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		if (tx < 0 || tx >= layoutSize.X) {
			return false;
		}
		if (ty >= layoutSize.Y) {
			if (_pitType == PitType::StandOnPlatform) {
				return false;
			}
			ty = layoutSize.Y - 1;
		} else if (ty < 0) {
			ty = 0;
		}

		LayerTile& tile = _layers[_sprLayerIndex].Layout[ty * layoutSize.X + tx];
		std::int32_t tileId = ResolveTileID(tile);
		TileSet* tileSet = ResolveTileSet(tileId);
		return (tileSet == nullptr || tileSet->IsTileMaskEmpty(tileId));
	}

	bool TileMap::IsTileDestructible(std::int32_t tx, std::int32_t ty)
	{
		if (_sprLayerIndex == -1) {
			return false;
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		if (tx < 0 || ty < 0 || tx >= layoutSize.X || ty >= layoutSize.Y) {
			return false;
		}

		// The player can eventually pass through these by destroying them. Collapsing tiles are intentionally
		// excluded - the player stands on (and jumps over) them, they're not a passage.
		const LayerTile& tile = _layers[_sprLayerIndex].Layout[ty * layoutSize.X + tx];
		return (tile.DestructType == TileDestructType::Weapon || tile.DestructType == TileDestructType::Speed ||
				tile.DestructType == TileDestructType::Special);
	}

	bool TileMap::IsTileOneWay(std::int32_t tx, std::int32_t ty)
	{
		if (_sprLayerIndex == -1) {
			return false;
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		if (tx < 0 || ty < 0 || tx >= layoutSize.X || ty >= layoutSize.Y) {
			return false;
		}

		const LayerTile& tile = _layers[_sprLayerIndex].Layout[ty * layoutSize.X + tx];
		return ((tile.Flags & LayerTileFlags::OneWay) == LayerTileFlags::OneWay);
	}

	bool TileMap::IsTileCornerEmpty(std::int32_t tx, std::int32_t ty, std::int32_t cornerX, std::int32_t cornerY)
	{
		if (_sprLayerIndex == -1) {
			return true;
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		if (tx < 0 || ty < 0 || tx >= layoutSize.X || ty >= layoutSize.Y) {
			return false;
		}

		const LayerTile& tile = _layers[_sprLayerIndex].Layout[ty * layoutSize.X + tx];
		std::int32_t tileId = ResolveTileID(tile);
		TileSet* tileSet = ResolveTileSet(tileId);
		if (tileSet == nullptr || tileSet->IsTileMaskEmpty(tileId)) {
			return true;
		}
		if (tileSet->IsTileMaskFilled(tileId)) {
			return false;
		}

		// Check whether the ~1/3 corner of the tile mask (e.g., the empty triangle of a 45-degree slope) is clear,
		// so the path tracer can squeeze a diagonal move through partially-solid slope tiles
		constexpr std::int32_t Size = TileSet::DefaultTileSize;
		constexpr std::int32_t Corner = Size / 3;
		std::int32_t left = (cornerX < 0 ? 0 : Size - Corner);
		std::int32_t right = (cornerX < 0 ? Corner - 1 : Size - 1);
		std::int32_t top = (cornerY < 0 ? 0 : Size - Corner);
		std::int32_t bottom = (cornerY < 0 ? Corner - 1 : Size - 1);

		if ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX) {
			std::int32_t left2 = left;
			left = (Size - 1 - right);
			right = (Size - 1 - left2);
		}
		if ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY) {
			std::int32_t top2 = top;
			top = (Size - 1 - bottom);
			bottom = (Size - 1 - top2);
		}

		// Packed mask: one 32-bit row word tests the whole [left..right] column range at once
		const std::uint8_t* mask = tileSet->GetTileMask(tileId);
		const std::uint32_t rangeMask = (~0u >> (31 - right)) & (~0u << left);
		for (std::int32_t ry = top; ry <= bottom; ry++) {
			if (TileSet::GetTileMaskRow(mask, ry) & rangeMask) {
				return false;
			}
		}
		return true;
	}

	bool TileMap::IsTilePartiallySolid(std::int32_t tx, std::int32_t ty)
	{
		if (_sprLayerIndex == -1) {
			return false;
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		if (tx < 0 || ty < 0 || tx >= layoutSize.X || ty >= layoutSize.Y) {
			return false;
		}

		// True if the tile's collision mask is neither fully empty nor fully filled (e.g., a slope or a thin
		// solid band) - the player rests on its solid part rather than falling through it
		const LayerTile& tile = _layers[_sprLayerIndex].Layout[ty * layoutSize.X + tx];
		std::int32_t tileId = ResolveTileID(tile);
		TileSet* tileSet = ResolveTileSet(tileId);
		return (tileSet != nullptr && !tileSet->IsTileMaskEmpty(tileId) && !tileSet->IsTileMaskFilled(tileId));
	}

	bool TileMap::IsTileTrigger(std::int32_t tx, std::int32_t ty)
	{
		if (_sprLayerIndex == -1) {
			return false;
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		if (tx < 0 || ty < 0 || tx >= layoutSize.X || ty >= layoutSize.Y) {
			return false;
		}

		// A trigger-controlled tile, toggled solid/empty by a trigger crate (see SetTrigger)
		const LayerTile& tile = _layers[_sprLayerIndex].Layout[ty * layoutSize.X + tx];
		return ((tile.DestructType & TileDestructType::Trigger) == TileDestructType::Trigger);
	}

	bool TileMap::IsTilePointEmpty(std::int32_t x, std::int32_t y, bool downwards)
	{
		if (_sprLayerIndex == -1) {
			return true;
		}

		auto& sprLayer = _layers[_sprLayerIndex];
		const std::int32_t limitRightPx = sprLayer.LayoutSize.X * TileSet::DefaultTileSize;
		const std::int32_t limitBottomPx = sprLayer.LayoutSize.Y * TileSet::DefaultTileSize;

		// Out-of-level coordinates count as solid walls, exactly as in IsTileEmpty()
		if (x < 0 || x >= limitRightPx) {
			return false;
		}
		if (y >= limitBottomPx) {
			if (_pitType == PitType::StandOnPlatform) {
				return false;
			}
			y = limitBottomPx - 1;
		} else if (y < 0) {
			y = 0;
		}

		LayerTile& tile = sprLayer.Layout[(y / TileSet::DefaultTileSize) * sprLayer.LayoutSize.X + (x / TileSet::DefaultTileSize)];
		if (tile.HasSuspendType != SuspendType::None ||
			((tile.Flags & LayerTileFlags::OneWay) == LayerTileFlags::OneWay && !downwards)) {
			return true;
		}

		std::int32_t tileId = ResolveTileID(tile);
		TileSet* tileSet = ResolveTileSet(tileId);
		if (tileSet == nullptr || tileSet->IsTileMaskEmpty(tileId)) {
			return true;
		}
		if (tileSet->IsTileMaskFilled(tileId)) {
			return false;
		}

		std::int32_t px = x % TileSet::DefaultTileSize;
		std::int32_t py = y % TileSet::DefaultTileSize;
		if ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX) {
			px = TileSet::DefaultTileSize - 1 - px;
		}
		if ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY) {
			py = TileSet::DefaultTileSize - 1 - py;
		}
		return (TileSet::GetTileMaskRow(tileSet->GetTileMask(tileId), py) & (1u << px)) == 0;
	}

	bool TileMap::IsTileEmpty(const AABBf& aabb, TileCollisionParams& params)
	{
		if (_sprLayerIndex == -1) {
			return true;
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;

		std::int32_t limitRightPx = layoutSize.X * TileSet::DefaultTileSize;
		std::int32_t limitBottomPx = layoutSize.Y * TileSet::DefaultTileSize;

		// Consider out-of-level coordinates as solid walls
		if (aabb.L < 0 || aabb.R >= limitRightPx) {
			return false;
		}
		if (aabb.B >= limitBottomPx && _pitType == PitType::StandOnPlatform) {
			return false;
		}

		// Check all covered tiles for collisions; if all are empty, no need to do pixel collision checking
		std::int32_t hx1 = std::max<std::int32_t>((std::int32_t)aabb.L, 0);
		std::int32_t hx2 = std::min((std::int32_t)std::ceil(aabb.R), limitRightPx - 1);
		std::int32_t hy1 = std::clamp<std::int32_t>((std::int32_t)aabb.T, 0, limitBottomPx - 2);
		std::int32_t hy2 = std::clamp<std::int32_t>((std::int32_t)std::ceil(aabb.B), 1, limitBottomPx - 1);

		std::int32_t hx1t = hx1 / TileSet::DefaultTileSize;
		std::int32_t hx2t = hx2 / TileSet::DefaultTileSize;
		std::int32_t hy1t = hy1 / TileSet::DefaultTileSize;
		std::int32_t hy2t = hy2 / TileSet::DefaultTileSize;

		auto* sprLayerLayout = _layers[_sprLayerIndex].Layout.get();

		for (std::int32_t y = hy1t; y <= hy2t; y++) {
			for (std::int32_t x = hx1t; x <= hx2t; x++) {
			RecheckTile:
				LayerTile& tile = sprLayerLayout[y * layoutSize.X + x];

				if (tile.DestructType == TileDestructType::Weapon && (params.DestructType & TileDestructType::Weapon) == TileDestructType::Weapon) {
					if ((tile.TileParams & (1 << (std::uint16_t)params.UsedWeaponType)) != 0) {
						if (AdvanceDestructibleTileAnimation(tile, x, y, params.WeaponStrength, "SceneryDestruct"_s)) {
							params.TilesDestroyed++;
							if (params.WeaponStrength <= 0) {
								return false;
							} else {
								goto RecheckTile;
							}
						}
					} else if (params.UsedWeaponType == WeaponType::Freezer && tile.DestructFrameIndex < GetTileDestructibleFrameCount(tile)) {
						std::int32_t tx = x * TileSet::DefaultTileSize + TileSet::DefaultTileSize / 2;
						std::int32_t ty = y * TileSet::DefaultTileSize + TileSet::DefaultTileSize / 2;
						_owner->OnTileFrozen(tx, ty);
						return false;
					}
				} else if (tile.DestructType == TileDestructType::Special && (params.DestructType & TileDestructType::Special) == TileDestructType::Special) {
					if ((params.DestructType & TileDestructType::VerticalMove) != TileDestructType::VerticalMove ||
						(y + 1) * TileSet::DefaultTileSize <= (hy1 + 8) || (hy2 - 8) <= y * TileSet::DefaultTileSize) {
						std::int32_t amount = 1;
						if (AdvanceDestructibleTileAnimation(tile, x, y, amount, "SceneryDestruct"_s)) {
							params.TilesDestroyed++;
							goto RecheckTile;
						}
					}
				} else if (tile.DestructType == TileDestructType::Speed && (params.DestructType & TileDestructType::Speed) == TileDestructType::Speed) {
					std::int32_t amount = 1;
					if (tile.TileParams <= params.Speed && AdvanceDestructibleTileAnimation(tile, x, y, amount, "SceneryDestruct"_s)) {
						params.TilesDestroyed++;
						goto RecheckTile;
					}
				} else if (tile.DestructType == TileDestructType::Collapse && (params.DestructType & TileDestructType::Collapse) == TileDestructType::Collapse) {
					// O(1) membership check via a runtime tile flag instead of scanning _activeCollapsingTiles
					if ((tile.Flags & LayerTileFlags::Collapsing) != LayerTileFlags::Collapsing) {
						tile.Flags |= LayerTileFlags::Collapsing;
						_activeCollapsingTiles.emplace_back(x, y);
						params.TilesDestroyed++;
					}
				}

				if ((params.DestructType & TileDestructType::IgnoreSolidTiles) != TileDestructType::IgnoreSolidTiles &&
					tile.HasSuspendType == SuspendType::None && ((tile.Flags & LayerTileFlags::OneWay) != LayerTileFlags::OneWay || params.Downwards)) {
					std::int32_t tileId = ResolveTileID(tile);
					TileSet* tileSet = ResolveTileSet(tileId);
					if (tileSet == nullptr || tileSet->IsTileMaskEmpty(tileId)) {
						continue;
					}

					// The clipped pixel window below is always non-empty for a covered tile, so a fully
					// filled mask is guaranteed to collide - skip the per-pixel scan (flips don't matter
					// for a fully filled mask)
					if (tileSet->IsTileMaskFilled(tileId)) {
						return false;
					}

					std::int32_t tx = x * TileSet::DefaultTileSize;
					std::int32_t ty = y * TileSet::DefaultTileSize;

					std::int32_t left = std::max<std::int32_t>(hx1 - tx, 0);
					std::int32_t right = std::min(hx2 - tx, TileSet::DefaultTileSize - 1);
					std::int32_t top = std::max<std::int32_t>(hy1 - ty, 0);
					std::int32_t bottom = std::min(hy2 - ty, TileSet::DefaultTileSize - 1);

					if ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX) {
						std::int32_t left2 = left;
						left = (TileSet::DefaultTileSize - 1 - right);
						right = (TileSet::DefaultTileSize - 1 - left2);
					}
					if ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY) {
						std::int32_t top2 = top;
						top = (TileSet::DefaultTileSize - 1 - bottom);
						bottom = (TileSet::DefaultTileSize - 1 - top2);
					}

					// Fast path: for tiles whose every column is vertically contiguous, an exact
					// per-column span overlap test replaces the per-pixel scan. left/right/top/bottom
					// are already flip-adjusted into mask space, and top/bottom are still row indices here.
					if (tileSet->IsColumnContiguous(tileId)) {
						const std::uint8_t* spans = tileSet->GetColumnSpans(tileId);
						for (std::int32_t rx = left; rx <= right; rx++) {
							std::int32_t spanTop = spans[rx * 2];
							std::int32_t spanBottom = spans[rx * 2 + 1];
							// Empty columns have spanTop == 0xFF, which never satisfies spanTop <= bottom
							if (spanTop <= bottom && spanBottom >= top) {
								return false;
							}
						}
						continue;
					}

					// Packed mask: one 32-bit row word tests the whole [left..right] column range at once
					const std::uint8_t* mask = tileSet->GetTileMask(tileId);
					const std::uint32_t rangeMask = (~0u >> (31 - right)) & (~0u << left);
					for (std::int32_t ry = top; ry <= bottom; ry++) {
						if (TileSet::GetTileMaskRow(mask, ry) & rangeMask) {
							return false;
						}
					}
				}
			}
		}

		return true;
	}

	bool TileMap::CanBeDestroyed(const AABBf& aabb, TileCollisionParams& params)
	{
		if (_sprLayerIndex == -1) {
			return true;
		}

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;

		std::int32_t limitRightPx = layoutSize.X * TileSet::DefaultTileSize;
		std::int32_t limitBottomPx = layoutSize.Y * TileSet::DefaultTileSize;

		// Consider out-of-level coordinates as solid walls
		if (aabb.L < 0 || aabb.R >= limitRightPx) {
			return false;
		}
		if (aabb.B >= limitBottomPx && _pitType == PitType::StandOnPlatform) {
			return false;
		}

		// Check all covered tiles for collisions; if all are empty, no need to do pixel collision checking
		std::int32_t hx1 = std::max<std::int32_t>((std::int32_t)aabb.L, 0);
		std::int32_t hx2 = std::min((std::int32_t)std::ceil(aabb.R), limitRightPx - 1);
		std::int32_t hy1 = std::clamp<std::int32_t>((std::int32_t)aabb.T, 0, limitBottomPx - 2);
		std::int32_t hy2 = std::clamp<std::int32_t>((std::int32_t)std::ceil(aabb.B), 1, limitBottomPx - 1);

		std::int32_t hx1t = hx1 / TileSet::DefaultTileSize;
		std::int32_t hx2t = hx2 / TileSet::DefaultTileSize;
		std::int32_t hy1t = hy1 / TileSet::DefaultTileSize;
		std::int32_t hy2t = hy2 / TileSet::DefaultTileSize;

		auto* sprLayerLayout = _layers[_sprLayerIndex].Layout.get();

		for (std::int32_t y = hy1t; y <= hy2t; y++) {
			for (std::int32_t x = hx1t; x <= hx2t; x++) {
				LayerTile& tile = sprLayerLayout[y * layoutSize.X + x];

				if ((tile.DestructType & TileDestructType::Weapon) == TileDestructType::Weapon && (params.DestructType & TileDestructType::Weapon) == TileDestructType::Weapon) {
					if (tile.DestructFrameIndex < GetTileDestructibleFrameCount(tile) &&
						((tile.TileParams & (1 << (std::uint16_t)params.UsedWeaponType)) != 0 || params.UsedWeaponType == WeaponType::Freezer)) {
						return true;
					}
				} else if ((tile.DestructType & TileDestructType::Special) == TileDestructType::Special && (params.DestructType & TileDestructType::Special) == TileDestructType::Special) {
					if ((params.DestructType & TileDestructType::VerticalMove) != TileDestructType::VerticalMove ||
						(y + 1) * TileSet::DefaultTileSize <= (hy1 + 8) || (hy2 - 8) <= y * TileSet::DefaultTileSize) {
						if (tile.DestructFrameIndex < GetTileDestructibleFrameCount(tile)) {
							return true;
						}
					}
				} else if ((tile.DestructType & TileDestructType::Speed) == TileDestructType::Speed && (params.DestructType & TileDestructType::Speed) == TileDestructType::Speed) {
					if (tile.DestructFrameIndex < GetTileDestructibleFrameCount(tile) && tile.TileParams <= params.Speed) {
						return true;
					}
				} else if ((tile.DestructType & TileDestructType::Collapse) == TileDestructType::Collapse && (params.DestructType & TileDestructType::Collapse) == TileDestructType::Collapse) {
					if ((tile.Flags & LayerTileFlags::Collapsing) != LayerTileFlags::Collapsing) {
						return true;
					}
				}

				if ((params.DestructType & TileDestructType::IgnoreSolidTiles) != TileDestructType::IgnoreSolidTiles &&
					tile.HasSuspendType == SuspendType::None && ((tile.Flags & LayerTileFlags::OneWay) != LayerTileFlags::OneWay || params.Downwards)) {
					std::int32_t tileId = ResolveTileID(tile);
					TileSet* tileSet = ResolveTileSet(tileId);
					if (tileSet == nullptr || tileSet->IsTileMaskEmpty(tileId)) {
						continue;
					}

					// The clipped pixel window below is always non-empty for a covered tile, so a fully
					// filled mask is guaranteed to collide - skip the per-pixel scan (flips don't matter
					// for a fully filled mask)
					if (tileSet->IsTileMaskFilled(tileId)) {
						return false;
					}

					std::int32_t tx = x * TileSet::DefaultTileSize;
					std::int32_t ty = y * TileSet::DefaultTileSize;

					std::int32_t left = std::max<std::int32_t>(hx1 - tx, 0);
					std::int32_t right = std::min(hx2 - tx, TileSet::DefaultTileSize - 1);
					std::int32_t top = std::max<std::int32_t>(hy1 - ty, 0);
					std::int32_t bottom = std::min(hy2 - ty, TileSet::DefaultTileSize - 1);

					if ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX) {
						std::int32_t left2 = left;
						left = (TileSet::DefaultTileSize - 1 - right);
						right = (TileSet::DefaultTileSize - 1 - left2);
					}
					if ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY) {
						std::int32_t top2 = top;
						top = (TileSet::DefaultTileSize - 1 - bottom);
						bottom = (TileSet::DefaultTileSize - 1 - top2);
					}

					// Fast path: for tiles whose every column is vertically contiguous, an exact
					// per-column span overlap test replaces the per-pixel scan. left/right/top/bottom
					// are already flip-adjusted into mask space, and top/bottom are still row indices here.
					if (tileSet->IsColumnContiguous(tileId)) {
						const std::uint8_t* spans = tileSet->GetColumnSpans(tileId);
						for (std::int32_t rx = left; rx <= right; rx++) {
							std::int32_t spanTop = spans[rx * 2];
							std::int32_t spanBottom = spans[rx * 2 + 1];
							// Empty columns have spanTop == 0xFF, which never satisfies spanTop <= bottom
							if (spanTop <= bottom && spanBottom >= top) {
								return false;
							}
						}
						continue;
					}

					// Packed mask: one 32-bit row word tests the whole [left..right] column range at once
					const std::uint8_t* mask = tileSet->GetTileMask(tileId);
					const std::uint32_t rangeMask = (~0u >> (31 - right)) & (~0u << left);
					for (std::int32_t ry = top; ry <= bottom; ry++) {
						if (TileSet::GetTileMaskRow(mask, ry) & rangeMask) {
							return false;
						}
					}
				}
			}
		}

		return false;
	}

	SuspendType TileMap::GetTileSuspendState(float x, float y)
	{
		constexpr std::int32_t Tolerance = 4;

		if (_sprLayerIndex == -1) {
			return SuspendType::None;
		}

		std::int32_t tx = (std::int32_t)x / TileSet::DefaultTileSize;
		std::int32_t ty = (std::int32_t)y / TileSet::DefaultTileSize;

		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		if (tx < 0 || ty < 0 || tx >= layoutSize.X || ty >= layoutSize.Y) {
			return SuspendType::None;
		}

		TileMapLayer& layer = _layers[_sprLayerIndex];
		LayerTile& tile = layer.Layout[tx + ty * layer.LayoutSize.X];
		if (tile.HasSuspendType == SuspendType::None) {
			return SuspendType::None;
		}

		std::int32_t tileId = ResolveTileID(tile);
		TileSet* tileSet = ResolveTileSet(tileId);
		if (tileSet == nullptr) {
			return SuspendType::None;
		}

		const std::uint8_t* mask = tileSet->GetTileMask(tileId);

		std::int32_t rx = (std::int32_t)x & 31;
		std::int32_t ry = (std::int32_t)y & 31;

		if ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX) {
			rx = (TileSet::DefaultTileSize - 1 - rx);
		}
		if ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY) {
			ry = (TileSet::DefaultTileSize - 1 - ry);
		}

		// Walk the tolerance window bottom-up, testing column rx's bit in each packed row. The window is
		// clipped to the tile on purpose - it decides where exactly the player ends up hanging.
		const std::int32_t top = std::max<std::int32_t>(ry - Tolerance, 0);
		const std::int32_t bottom = std::min(ry + Tolerance, TileSet::DefaultTileSize - 1);

		for (std::int32_t row = bottom; row >= top; row--) {
			if (TileSet::IsTileMaskBitSet(mask, rx, row)) {
				return tile.HasSuspendType;
			}
		}

		return SuspendType::None;
	}

	SuspendType TileMap::GetTileSuspendState(float x, float y, float toleranceX, float toleranceUp, float toleranceDown, Vector2f& snapOffset)
	{
		snapOffset = Vector2f(0.0f, 0.0f);

		if (_sprLayerIndex == -1) {
			return SuspendType::None;
		}

		TileMapLayer& layer = _layers[_sprLayerIndex];

		std::int32_t originX = (std::int32_t)x;
		std::int32_t originY = (std::int32_t)y;
		std::int32_t left = std::max<std::int32_t>(originX - (std::int32_t)toleranceX, 0);
		std::int32_t right = std::min<std::int32_t>(originX + (std::int32_t)toleranceX, layer.LayoutSize.X * TileSet::DefaultTileSize - 1);
		std::int32_t top = std::max<std::int32_t>(originY - (std::int32_t)toleranceUp, 0);
		std::int32_t bottom = std::min<std::int32_t>(originY + (std::int32_t)toleranceDown, layer.LayoutSize.Y * TileSet::DefaultTileSize - 1);
		if (left > right || top > bottom) {
			return SuspendType::None;
		}

		std::int32_t txLeft = left / TileSet::DefaultTileSize;
		std::int32_t txRight = right / TileSet::DefaultTileSize;
		std::int32_t tyTop = top / TileSet::DefaultTileSize;

		// Walk the tolerance box bottom-up, so the player always attaches to the lowest point in reach
		for (std::int32_t ty = bottom / TileSet::DefaultTileSize; ty >= tyTop; ty--) {
			std::int32_t tileOriginY = ty * TileSet::DefaultTileSize;
			std::int32_t rowTop = std::max<std::int32_t>(top - tileOriginY, 0);
			std::int32_t rowBottom = std::min(bottom - tileOriginY, TileSet::DefaultTileSize - 1);

			// Attachment points of all tiles in the row range are collected first, because the closest
			// one can be in any of them
			SuspendType foundType[TileSet::DefaultTileSize];
			std::int32_t foundX[TileSet::DefaultTileSize];
			for (std::int32_t row = rowTop; row <= rowBottom; row++) {
				foundType[row] = SuspendType::None;
				foundX[row] = 0;
			}

			for (std::int32_t tx = txLeft; tx <= txRight; tx++) {
				LayerTile& tile = layer.Layout[tx + ty * layer.LayoutSize.X];
				if (tile.HasSuspendType == SuspendType::None) {
					continue;
				}

				std::int32_t tileId = ResolveTileID(tile);
				TileSet* tileSet = ResolveTileSet(tileId);
				if (tileSet == nullptr) {
					continue;
				}

				bool flipX = ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX);
				bool flipY = ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY);

				std::int32_t tileOriginX = tx * TileSet::DefaultTileSize;
				std::int32_t columnLeft = std::max<std::int32_t>(left - tileOriginX, 0);
				std::int32_t columnRight = std::min(right - tileOriginX, TileSet::DefaultTileSize - 1);
				if (flipX) {
					std::int32_t columnLeftFlipped = (TileSet::DefaultTileSize - 1 - columnRight);
					columnRight = (TileSet::DefaultTileSize - 1 - columnLeft);
					columnLeft = columnLeftFlipped;
				}

				// Packed mask: one 32-bit row word tests the whole column range at once
				const std::uint8_t* mask = tileSet->GetTileMask(tileId);
				const std::uint32_t rangeMask = (~0u >> (31 - columnRight)) & (~0u << columnLeft);

				for (std::int32_t row = rowTop; row <= rowBottom; row++) {
					std::uint32_t maskRow = TileSet::GetTileMaskRow(mask, flipY ? (TileSet::DefaultTileSize - 1 - row) : row) & rangeMask;
					if (maskRow == 0) {
						continue;
					}

					for (std::int32_t column = columnLeft; column <= columnRight; column++) {
						if ((maskRow & (1u << column)) == 0) {
							continue;
						}

						std::int32_t candidateX = tileOriginX + (flipX ? (TileSet::DefaultTileSize - 1 - column) : column);
						if (foundType[row] == SuspendType::None || std::abs(candidateX - originX) < std::abs(foundX[row] - originX)) {
							foundType[row] = tile.HasSuspendType;
							foundX[row] = candidateX;
						}
					}
				}
			}

			for (std::int32_t row = rowBottom; row >= rowTop; row--) {
				if (foundType[row] != SuspendType::None) {
					snapOffset = Vector2f((float)foundX[row] - x, (float)(tileOriginY + row) - y);
					return foundType[row];
				}
			}
		}

		return SuspendType::None;
	}

	bool TileMap::AdvanceDestructibleTileAnimation(std::int32_t tx, std::int32_t ty, std::int32_t amount)
	{
		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		LayerTile& tile = _layers[_sprLayerIndex].Layout[tx + ty * layoutSize.X];
		return AdvanceDestructibleTileAnimation(tile, tx, ty, amount, {});
	}

	bool TileMap::AdvanceDestructibleTileAnimation(LayerTile& tile, std::int32_t tx, std::int32_t ty, std::int32_t& amount, StringView soundName)
	{
		if (amount <= 0) {
			return false;
		}

		if (tile.DestructAnimation >= _animatedTilesOffset) {
			AnimatedTile& anim = _animatedTiles[tile.DestructAnimation - _animatedTilesOffset];
			std::int32_t max = (std::int32_t)anim.Tiles.size() - 2;
			if (tile.DestructFrameIndex < max) {
				// Tile not destroyed yet, advance counter by one
				std::int32_t frameCount = std::min(amount, max - tile.DestructFrameIndex);

				tile.DestructFrameIndex = std::int16_t(tile.DestructFrameIndex + frameCount);
				tile.TileID = anim.Tiles[tile.DestructFrameIndex].TileID;
				if (tile.DestructFrameIndex >= max) {
					if (!soundName.empty()) {
						_owner->PlayCommonSfx(soundName, Vector3f(tx * TileSet::DefaultTileSize + (TileSet::DefaultTileSize / 2),
							ty * TileSet::DefaultTileSize + (TileSet::DefaultTileSize / 2), 0.0f), 1.0f, Random().FastFloat(0.9f, 1.1f));
					}
					CreateTileDebris(anim.Tiles[anim.Tiles.size() - 1].TileID, tx, ty);
				}

				amount -= frameCount;

				_owner->OnAdvanceDestructibleTileAnimation(tx, ty, frameCount);
				return true;
			}
		} else {
			if (tile.DestructFrameIndex == 0) {
				std::int32_t frameCount = 1;
				tile.DestructFrameIndex = std::int16_t(tile.DestructFrameIndex + frameCount);
				tile.TileID = 0; // Set to empty tile

				if (!soundName.empty()) {
					_owner->PlayCommonSfx(soundName, Vector3f(tx * TileSet::DefaultTileSize + (TileSet::DefaultTileSize / 2),
						ty * TileSet::DefaultTileSize + (TileSet::DefaultTileSize / 2), 0.0f), 1.0f, Random().FastFloat(0.9f, 1.1f));
				}
				CreateTileDebris(tile.DestructAnimation, tx, ty);

				amount -= frameCount;
				_owner->OnAdvanceDestructibleTileAnimation(tx, ty, frameCount);
				return true;
			}
		}
		
		return false;
	}

	void TileMap::AdvanceCollapsingTileTimers(float timeMult)
	{
		ZoneScopedC(0xA09359);

		_collapsingTimer -= timeMult;
		if (_collapsingTimer > 0.0f) {
			return;
		}

		_collapsingTimer = 1.0f;

		const Vector2i& layoutSize = _layers[_sprLayerIndex].LayoutSize;

		auto it = _activeCollapsingTiles.begin();
		while (it != _activeCollapsingTiles.end()) {
			Vector2i tilePos = *it;
			auto& tile = _layers[_sprLayerIndex].Layout[tilePos.X + tilePos.Y * layoutSize.X];
			if (tile.TileParams == 0) {
				std::int32_t amount = 1;
				if (!AdvanceDestructibleTileAnimation(tile, tilePos.X, tilePos.Y, amount, "SceneryCollapse"_s)) {
					tile.DestructType = TileDestructType::None;
					tile.Flags = tile.Flags & ~LayerTileFlags::Collapsing;
					it = _activeCollapsingTiles.eraseUnordered(it);
					continue;
				} else {
					tile.TileParams = 4;
				}
			} else {
				tile.TileParams--;
			}
			++it;
		}
	}

	void TileMap::DrawLayer(RenderQueue& renderQueue, TileMapLayer& layer, const Rectf& cullingRect, Vector2f viewCenter)
	{
		ZoneScopedNC("Layer", 0xA09359);

		if (!layer.Visible || layer.Excluded) {
			return;
		}

		Vector2i tileCount = layer.LayoutSize;

		// Get current layer offsets and speeds
		float loX = layer.Description.OffsetX;
		float loY = layer.Description.OffsetY - (layer.Description.UseInherentOffset ? (cullingRect.H - 200) / 2 : 0) + 1;

		// Find out coordinates for a tile from outside the boundaries from topleft corner of the screen 
		float x1 = cullingRect.X - HardcodedOffset;
		float y1 = cullingRect.Y - HardcodedOffset;

		// Without the warped background pass, a sky layer is just an ordinary repeating tile layer and has to
		// be drawn with the plain tile renderer. Leaving it on the TexturedBackground shader made every tile
		// its own draw call - that effect is not batched, so a single 8x8 sky layer covering the screen cost
		// a few hundred of them - and fed flat tiles through a shader that samples a whole warped sheet.
		// Extended: a style a script chose other than the warp and the tunnel is drawn by its own code below
		// (and the tunnel, if a script chose it or changed it: a level's own is left to the shader as it was)
		const bool scriptTunnel = (layer.Texture.Surface != 0 && layer.Texture.Style == LayerTexture::Tunnel
			&& (layer.Texture.Surface >= 2 || layer.Description.RendererType != LayerRendererType::Circle
				|| layer.Texture.Option || layer.Texture.ParamX != 0.5f || layer.Texture.ParamY != 0.5f));
		// (and the warp horizon, the same, or with other fade settings than the level's)
		const bool scriptWarp = (layer.Texture.Surface != 0 && layer.Texture.Style == LayerTexture::WarpHorizon
			&& (layer.Texture.Surface >= 2 || layer.Description.RendererType != LayerRendererType::Sky
				|| layer.Texture.ParamX != 0.5f || layer.Texture.ParamY != 0.5f || layer.Texture.Fade == 0
				|| layer.Texture.Red != (std::uint8_t)std::round(layer.Description.Color.X * 255.0f)
				|| layer.Texture.Green != (std::uint8_t)std::round(layer.Description.Color.Y * 255.0f)
				|| layer.Texture.Blue != (std::uint8_t)std::round(layer.Description.Color.Z * 255.0f)
				|| layer.Texture.Option != (layer.Description.Color.W > 0.0f)));
		const bool scriptTextured = (layer.Texture.Surface != 0 && (layer.Texture.Style >= 2 || scriptTunnel || scriptWarp));
		const bool isProceduralLayer = !scriptTextured && (layer.Description.RendererType == LayerRendererType::Circle
			? SupportsTexturedBackgroundCircle
			: (layer.Description.RendererType == LayerRendererType::Sky ? SupportsTexturedBackground : false));

		LayerRendererType rendererType = layer.Description.RendererType;
		Vector4f layerColor = layer.Description.Color;
		if (!isProceduralLayer && rendererType >= LayerRendererType::Sky && rendererType <= LayerRendererType::Circle) {
			rendererType = LayerRendererType::Default;
			// A sky layer's colour is the horizon tint the warped background shader blends towards (and its
			// W enables the star field), not a per-tile modulation. Handing it to the plain tile renderer
			// darkened the whole layer - and a level with a black horizon lost its background entirely.
			layerColor = Vector4f(1.0f, 1.0f, 1.0f, 1.0f);
		}

		// (a picture of its own is drawn whatever the size of the layer)
		bool hasCustomTexture = (_customTextureLayer >= 0 && _customTextureLayer < (std::int32_t)_layers.size() && &_layers[_customTextureLayer] == &layer);
		if (isProceduralLayer && ((tileCount.Y == 8 && tileCount.X == 8) || hasCustomTexture)) {
			constexpr float PerspectiveSpeedX = 0.4f;
			constexpr float PerspectiveSpeedY = 0.16f;
			RenderTexturedBackground(renderQueue, cullingRect, viewCenter, layer, x1 * PerspectiveSpeedX + loX, y1 * PerspectiveSpeedY + loY);
		} else {
			Vector2f position = GetLayerPosition(layer, cullingRect);
			float xt = position.X, yt = position.Y;

			if (scriptTextured) {
				// (JJ2+ keeps the auto scrolling out of a textured layer's position: 0x10228710 adds autoSpeed times the
				// frame to the picture's instead)
				Vector2f still = GetLayerPosition(layer, cullingRect, true);
				xt = still.X;
				yt = still.Y;
				TextureView view;
				if (!GetTextureView(layer, cullingRect, xt + HardcodedOffset, yt + HardcodedOffset, view)) {
					// (an inner surface whose layer is out of sight)
					return;
				}
				// The picture's position (0x10228710): the layer's on the full screen surfaces; on the inner ones the
				// camera's times the inner speeds, plus the inner auto speeds a tick
				float px = xt + HardcodedOffset + layer.Description.AutoSpeedX * (float)layer.Texture.Ticks;
				float py = yt + HardcodedOffset + layer.Description.AutoSpeedY * (float)layer.Texture.Ticks;
				if (layer.Texture.Surface >= 3) {
					px = cullingRect.X * layer.Texture.InnerSpeedX + layer.Texture.InnerAutoSpeedX * (float)layer.Texture.Ticks;
					py = cullingRect.Y * layer.Texture.InnerSpeedY + layer.Texture.InnerAutoSpeedY * (float)layer.Texture.Ticks;
				}
				switch (layer.Texture.Style) {
					case LayerTexture::Wave: DrawWaveLayer(renderQueue, layer, cullingRect, view, px, py); return;
					case LayerTexture::Cylinder: DrawCylinderLayer(renderQueue, layer, cullingRect, view, px, py); return;
					case LayerTexture::Menu: DrawMenuLayer(renderQueue, layer, cullingRect, view); return;
					case LayerTexture::TileMenu: DrawTileMenuLayer(renderQueue, layer, cullingRect, view); return;
					case LayerTexture::Reflection: DrawReflectionLayer(renderQueue, layer, cullingRect, view, px, py); return;
				}
				if (scriptWarp) {
					DrawWarpHorizonLayer(renderQueue, layer, cullingRect, view, px, py);
					return;
				}
				if (scriptTunnel) {
					DrawTunnelLayer(renderQueue, layer, cullingRect, view, px, py);
					return;
				}
			}

			// Calculate the index (on the layer map) of the first tile that needs to be drawn to the position determined earlier
			std::int32_t tileX, tileY, tileAbsX, tileAbsY;

			// Get the actual tile coords on the layer layout
			if (xt > 0) {
				tileAbsX = (std::int32_t)std::floor(xt / (float)TileSet::DefaultTileSize);
				tileX = tileAbsX % tileCount.X;
			} else {
				tileAbsX = (std::int32_t)std::ceil(xt / (float)TileSet::DefaultTileSize);
				tileX = tileAbsX % tileCount.X;
				while (tileX < 0) {
					tileX += tileCount.X;
				}
			}

			if (yt > 0) {
				tileAbsY = (std::int32_t)std::floor(yt / (float)TileSet::DefaultTileSize);
				tileY = tileAbsY % tileCount.Y;
			} else {
				tileAbsY = (std::int32_t)std::ceil(yt / (float)TileSet::DefaultTileSize);
				tileY = tileAbsY % tileCount.Y;
				while (tileY < 0) {
					tileY += tileCount.Y;
				}
			}

			// Update x1 and y1 with the remainder, so that we start at the tile boundary
			// minus 1, because indices are updated in the beginning of the loops
			float remX = fmodf(xt, (float)TileSet::DefaultTileSize);
			float remY = fmodf(yt, (float)TileSet::DefaultTileSize);
			x1 -= remX - (float)TileSet::DefaultTileSize;
			y1 -= remY - (float)TileSet::DefaultTileSize;
			
			// Save the tile X at the left border so that we can roll back to it at the start of every row
			std::int32_t tileXs = tileX;

			// Calculate the last coordinates we want to draw to
			float x3 = x1 + (TileSet::DefaultTileSize * 2) + cullingRect.W;
			float y3 = y1 + (TileSet::DefaultTileSize * 2) + cullingRect.H;

#if defined(WITH_RHI_SOFTWARE)
			// Whether every non-zero entry of the sprite palette (row 0, the one tile layers sample) is fully
			// opaque. Combined with a tile's IsTileFilled() flag (no index-0 texel, the transparent base
			// entry) this proves the tile draws all 32x32 pixels opaque, so it may go out with blending off
			// (see below). Scanned per call because scripts can recolor the palette at any time; very few
			// tilesets ship translucent palette entries, and those simply keep the blended path everywhere.
			bool spritePaletteOpaque = true;
			{
				auto palettes = ContentResolver::Get().GetPalettes();
				for (std::int32_t i = 1; i < ContentResolver::ColorsPerPalette; i++) {
					if ((palettes[i] >> 24) != 255) {
						spritePaletteOpaque = false;
						break;
					}
				}
			}
#endif

			// Standard tile layers backed by a single tileset are drawn as one mesh (one draw call for the whole
			// visible layer, or one per texture chunk when the device texture-size limit split the tileset
			// atlas). Other renderer types (tinted/solid) and multi-tileset levels fall back to one command
			// per tile.
#if defined(TILEMAP_USE_SINGLE_DRAW)
			bool meshMode = (rendererType == LayerRendererType::Default && _tileSets.size() == 1 && _tileSets[0].Data != nullptr);
			TileSet* meshTileSet = (meshMode ? _tileSets[0].Data.get() : nullptr);
			// One vertex buffer per chunk, rented on first use - a layer usually touches only some of them.
			// Indices rather than pointers, because renting can grow (and so reallocate) _meshVertices.
			SmallVector<std::int32_t, 2> chunkVertices;
			if DEATH_LIKELY(meshMode) {
				chunkVertices.resize(meshTileSet->GetTextureCount(), -1);
			}
#	if defined(TILEMAP_GROUP_MESH_BY_TILE)
			_meshTileEntries.clear();
#	endif
#endif

			// Remembers the reciprocals of the last tile texture's dimensions across the walk below; a layer's
			// tiles overwhelmingly share one texture, so this turns four divisions per tile into two per layer
			Texture* lastTileTexture = nullptr;
			float lastTexInvW = 0.0f, lastTexInvH = 0.0f;

			// Y is the OUTER loop, so the walk runs along the layout's rows. `Layout` is indexed
			// `tileX + tileY * LayoutSize.X`, so with X outside (as it used to be) the inner step jumped a
			// whole row - 12 bytes per LayerTile times a level width of a couple of hundred, about 3 KB - and
			// every one of the ~200 tiles a layer visits landed on its own cache line. Along a row instead,
			// eighteen consecutive tiles share four lines. The same tiles are visited either way; only the
			// order the quads are appended in changes, and tiles of one layer never overlap.
			std::int32_t tile_yo = -1;
			for (float y2 = y1; y2 <= y3; y2 += TileSet::DefaultTileSize) {
				// A compare-and-wrap rather than a modulo: tileY is always already below tileCount.Y, so the
				// two agree, and an integer division is about 36 cycles on the consoles' in-order cores
				if (++tileY >= tileCount.Y) { tileY = 0; }
				tile_yo++;
				if (!layer.Description.RepeatY) {
					// If the current tile isn't in the first iteration of the layer vertically, skip this row
					if (tileAbsY + tile_yo + 1 < 0 || tileAbsY + tile_yo + 1 >= tileCount.Y) {
						continue;
					}
				}
				tileX = tileXs;
				std::int32_t tile_xo = -1;
				for (float x2 = x1; x2 <= x3; x2 += TileSet::DefaultTileSize) {
					// As above, and this one is per TILE rather than per row
					if (++tileX >= tileCount.X) { tileX = 0; }
					tile_xo++;

					LayerTile tile = layer.Layout[tileX + tileY * layer.LayoutSize.X];

					if (!layer.Description.RepeatX) {
						// If the current tile isn't in the first iteration of the layer horizontally, don't draw it
						if (tileAbsX + tile_xo + 1 < 0 || tileAbsX + tile_xo + 1 >= tileCount.X) {
							continue;
						}
					}

					std::int32_t tileId = ResolveTileID(tile);
					if (tileId == 0 || tile.Alpha == 0) {
						continue;
					}
					TileSet* tileSet = ResolveTileSet(tileId);
					if (tileSet == nullptr) {
						continue;
					}

#if defined(WITH_RHI_SOFTWARE)
					// Whether every pixel this tile samples is provably opaque (see spritePaletteOpaque
					// above). Read before ResolveTextureDiffuse(), which rebases the ID into its texture chunk
					const bool tileFilled = tileSet->IsTileFilled(tileId) && (!tileSet->IsIndexed || spritePaletteOpaque);
#endif

#if defined(TILEMAP_USE_SINGLE_DRAW)
					// Which texture chunk holds this tile. Has to be read BEFORE ResolveTextureDiffuse(), which
					// takes the ID by reference and rebases it into that chunk - afterwards the ID is always
					// below TilesPerTexture and this would collapse to chunk 0, drawing the whole layer out of
					// the first texture. A no-op single-texture lookup normally; only a device texture-size
					// limit small enough to split the tileset atlas (the consoles) makes it matter.
					// Through the atlas mapping first: where the atlas holds only the tiles this level uses, the
					// chunk a tile lives in follows its packed slot, not its ID. Kept in a local of its own so
					// ResolveTextureDiffuse() below still maps the ID itself exactly once.
					const std::int32_t tileSlot = tileSet->MapToAtlasSlot(tileId);
					const std::int32_t tileChunk = (tileSet->TilesPerTexture > 0 && tileSlot >= tileSet->TilesPerTexture
						? tileSlot / tileSet->TilesPerTexture : 0);
#endif
					Texture* tileTexture = tileSet->ResolveTextureDiffuse(tileId);
					if DEATH_UNLIKELY(tileTexture == nullptr) {
						continue;
					}

					// The two reciprocals depend only on the texture, and a layer's tiles overwhelmingly share
					// one, so they are remembered across iterations instead of dividing four times per tile.
					// The tile's row and column come from ONE integer division as well - the remainder is
					// recovered with a multiply. That is six divisions per tile removed, and on the consoles'
					// in-order cores a division is both slow (about 29 cycles for `div.s`, 36 for integer) and
					// unpipelined, which made this loop's arithmetic mostly waiting.
					if DEATH_UNLIKELY(tileTexture != lastTileTexture) {
						lastTileTexture = tileTexture;
						const Vector2i texSize = tileTexture->GetSize();
						lastTexInvW = (texSize.X > 0 ? 1.0f / float(texSize.X) : 0.0f);
						lastTexInvH = (texSize.Y > 0 ? 1.0f / float(texSize.Y) : 0.0f);
					}
					const std::int32_t tileRow = tileId / tileSet->TilesPerRow;
					const std::int32_t tileCol = tileId - tileRow * tileSet->TilesPerRow;
					float texScaleX = TileSet::DefaultTileSize * lastTexInvW;
					float texBiasX = (tileCol * (TileSet::DefaultTileSize + 2.0f) + 1.0f) * lastTexInvW;
					float texScaleY = TileSet::DefaultTileSize * lastTexInvH;
					float texBiasY = (tileRow * (TileSet::DefaultTileSize + 2.0f) + 1.0f) * lastTexInvH;

					// ToDo: Flip normal map somehow
					if ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX) {
						texBiasX += texScaleX;
						texScaleX *= -1;
					}
					if ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY) {
						texBiasY += texScaleY;
						texScaleY *= -1;
					}

					float x2r = x2, y2r = y2;
					if (!PreferencesCache::UnalignedViewport) {
						// MIPS and SH-4 have no floor instruction, so `std::floor` here is a real `jal floorf`
						// into libm - twice per tile. A truncating cast with the negative correction is the
						// same value for any coordinate that fits in an int32, which a tile position on
						// screen always does.
						const float tx = float(std::int32_t(x2r)), ty = float(std::int32_t(y2r));
						x2r = (tx > x2r ? tx - 1.0f : tx);
						y2r = (ty > y2r ? ty - 1.0f : ty);
					}

#if defined(TILEMAP_USE_SINGLE_DRAW)
					if DEATH_LIKELY(meshMode) {
#	if defined(TILEMAP_GROUP_MESH_BY_TILE)
						// Held back so the whole layer can be emitted grouped by atlas slot below; the quad this
						// would have appended is fully described by what goes into the entry
						_meshTileEntries.push_back({ x2r, y2r, texScaleX, texBiasX, texScaleY, texBiasY,
							tile.Alpha / 255.0f, (std::uint16_t)tileSlot, (std::uint16_t)tileChunk });
#	else
						// Accumulate this tile into its chunk's mesh; the layer tint and palette are applied once
						// per emitted mesh in EmitMesh(). The per-tile alpha rides along in the vertex color.
						std::int32_t& verticesIndex = chunkVertices[tileChunk];
						if (verticesIndex < 0) {
							verticesIndex = RentMeshVertices();
						}
						AppendTileQuad(_meshVertices[verticesIndex], x2r, y2r, (float)TileSet::DefaultTileSize,
							texScaleX, texBiasX, texScaleY, texBiasY, tile.Alpha / 255.0f);
#	endif
						continue;
					}
#endif

					TileCommandUniforms* commandUniforms;
					auto command = RentRenderCommand(rendererType, tileSet->IsIndexed, &commandUniforms);
					command->SetType(RenderCommand::Type::TileMap);
					command->GetMaterial().SetBlendingFactors(BlendingFactor::SrcAlpha, BlendingFactor::OneMinusSrcAlpha);

					commandUniforms->TexRect->SetFloatValue(texScaleX, texBiasX, texScaleY, texBiasY);
					commandUniforms->SpriteSize->SetFloatValue(TileSet::DefaultTileSize, TileSet::DefaultTileSize);

					Vector4f color = layerColor;
					color.W *= tile.Alpha / 255.0f;
					commandUniforms->Color->SetFloatVector(color.Data());

#if defined(WITH_RHI_SOFTWARE)
					// A fully opaque, unfaded tile draws the exact same bytes with blending off (src-over of
					// an opaque source is a copy), so hint it: the command keeps its painter's-order spot in
					// the transparent queue, but the software rasterizer overwrites instead of blending - and
					// culls every draw the tile hides (SwTileRenderer's reverse-painter cull: parallax layers
					// and actors behind solid ground stop costing anything). Worth nothing to a GPU backend -
					// it would only split its sprite batches - so it stays software-only.
					if (tileFilled && color.W >= 1.0f && rendererType == LayerRendererType::Default) {
						command->GetMaterial().SetOpaqueContentHint(true);
					}
#endif

					command->SetTransformation(Matrix4x4f::Translation(x2r, y2r, 0.0f));
					command->SetLayer(layer.Description.Depth);
					// Tiles use the default sprite palette (row 0, offset 0); binds the shared palette texture when
					// indexed. Open-coded rather than through ContentResolver::BindSpritePalette() so the palette
					// offset goes through the cached uniform instead of a by-name lookup per tile.
					command->GetMaterial().SetTexture(0, *tileTexture);
					if (tileSet->IsIndexed) {
						Texture* paletteTexture = ContentResolver::Get().GetPaletteTexture();
						if (paletteTexture != nullptr) {
							command->GetMaterial().SetTexture(1, *paletteTexture);
						}
						if (commandUniforms->PaletteOffset != nullptr) {
							commandUniforms->PaletteOffset->SetFloatValue(0.0f);
						}
					}

					renderQueue.AddCommand(command);
				}
			}

#if defined(TILEMAP_GROUP_MESH_BY_TILE)
			if DEATH_LIKELY(meshMode) {
				// The tiles of this layer are now emitted grouped by the atlas slot they sample rather than in
				// the screen order they were visited in, which is what lets the consumer's texture residency
				// serve every repeat of a tile id from the window already loaded (see the note above the gate).
				// Safe because a layer's visible tiles occupy DISJOINT screen cells - the two loops above step
				// one tile cell at a time and never revisit one, whatever the layer repeats - so nothing within
				// a layer's mesh is drawn over anything else in it and the submission order is unobservable.
				// Layers are never mixed: this reorders inside one DrawLayer() call only.
				//
				// A counting sort rather than a comparison one: the key is the packed atlas slot, so its range
				// is known and small (the atlas holds only the tiles the level uses), and a few hundred
				// dependent RDRAM loads per compare would have eaten the upload traffic it saves. The bucket
				// array is offset by the lowest slot on screen, which is usually a small fraction of the atlas.
				auto appendEntry = [&](const MeshTileEntry& entry) {
					std::int32_t& verticesIndex = chunkVertices[entry.Chunk];
					if (verticesIndex < 0) {
						verticesIndex = RentMeshVertices();
					}
					AppendTileQuad(_meshVertices[verticesIndex], entry.X, entry.Y, (float)TileSet::DefaultTileSize,
						entry.TexScaleX, entry.TexBiasX, entry.TexScaleY, entry.TexBiasY, entry.Alpha);
				};

				const std::uint32_t entryCount = (std::uint32_t)_meshTileEntries.size();
				if (entryCount > 1 && entryCount <= MaxGroupedMeshTiles) {
					std::uint32_t minSlot = UINT32_MAX, maxSlot = 0;
					for (const auto& entry : _meshTileEntries) {
						if (entry.Slot < minSlot) { minSlot = entry.Slot; }
						if (entry.Slot > maxSlot) { maxSlot = entry.Slot; }
					}
					const std::uint32_t bucketCount = maxSlot - minSlot + 2;
					_meshTileBuckets.resize_for_overwrite(bucketCount);
					std::memset(_meshTileBuckets.data(), 0, bucketCount * sizeof(std::uint16_t));
					for (const auto& entry : _meshTileEntries) {
						_meshTileBuckets[entry.Slot - minSlot + 1]++;
					}
					for (std::uint32_t i = 1; i < bucketCount; i++) {
						_meshTileBuckets[i] += _meshTileBuckets[i - 1];
					}
					_meshTileOrder.resize_for_overwrite(entryCount);
					for (std::uint32_t i = 0; i < entryCount; i++) {
						_meshTileOrder[_meshTileBuckets[_meshTileEntries[i].Slot - minSlot]++] = (std::uint16_t)i;
					}
					for (std::uint32_t i = 0; i < entryCount; i++) {
						appendEntry(_meshTileEntries[_meshTileOrder[i]]);
					}
				} else {
					// Nothing to group (or more tiles than the 16-bit order array indexes, which no viewport of
					// a tile layer reaches); emitted in the order they were visited
					for (const auto& entry : _meshTileEntries) {
						appendEntry(entry);
					}
				}
			}
#endif

#if defined(TILEMAP_USE_SINGLE_DRAW)
			if DEATH_LIKELY(meshMode) {
				// Whole visible layer is submitted as one command per touched texture chunk (or a few
				// <=64 KB pieces for very large layers). Tiles within a layer never overlap, so the order
				// between chunks doesn't matter - they all share the layer's depth.
				for (std::int32_t chunk = 0; chunk < (std::int32_t)chunkVertices.size(); chunk++) {
					const std::int32_t verticesIndex = chunkVertices[chunk];
					if (verticesIndex < 0 || _meshVertices[verticesIndex].empty()) {
						continue;
					}
					// Tiles use the default sprite palette (row 0, offset 0); every tile accumulated into these
					// vertices resolved to this chunk of the tileset atlas
					EmitMesh(renderQueue, _meshVertices[verticesIndex], *meshTileSet->TextureDiffuse[chunk],
						meshTileSet->IsIndexed, 0, layerColor, layer.Description.Depth, RenderCommand::Type::TileMap, false);
				}
			}
#endif
		}
	}

	Vector2f TileMap::GetLayerPosition(std::int32_t layerIndex, const Rectf& cullingRect) const
	{
		if (layerIndex < 0 || layerIndex >= (std::int32_t)_layers.size()) {
			return {};
		}
		// (a textured layer's without its auto scrolling, which JJ2+ adds to the picture's position only)
		const TileMapLayer& layer = _layers[layerIndex];
		Vector2f position = GetLayerPosition(layer, cullingRect, layer.Texture.Surface != 0);
		return Vector2f(position.X + HardcodedOffset, position.Y + HardcodedOffset);
	}

	Vector2f TileMap::GetLayerPosition(const TileMapLayer& layer, const Rectf& cullingRect, bool withoutAutoScroll) const
	{
		Vector2f viewCenter = cullingRect.Center();
		Vector2f autoScrolled = (withoutAutoScroll ? layer.AutoScrolled : Vector2f(0.0f, 0.0f));
		float loX = layer.Description.OffsetX - autoScrolled.X;
		float loY = layer.Description.OffsetY - autoScrolled.Y - (layer.Description.UseInherentOffset ? (cullingRect.H - 200) / 2 : 0) + 1;
		float x1 = cullingRect.X - HardcodedOffset;
		float y1 = cullingRect.Y - HardcodedOffset;

		float xt, yt;
		switch (layer.Description.SpeedModelX) {
			case LayerSpeedModel::AlwaysOnTop:
				xt = -HardcodedOffset;
				break;
			case LayerSpeedModel::FitLevel: {
				float progress = (float)viewCenter.X / (_layers[_sprLayerIndex].LayoutSize.X * TileSet::DefaultTileSize);
				xt = std::clamp(progress, 0.0f, 1.0f)
					* ((layer.LayoutSize.X * TileSet::DefaultTileSize) - cullingRect.W + HardcodedOffset)
					+ loX;
				break;
			}
			case LayerSpeedModel::SpeedMultipliers: {
				float progress = (float)viewCenter.X / (_layers[_sprLayerIndex].LayoutSize.X * TileSet::DefaultTileSize);
				progress = (layer.Description.SpeedX < layer.Description.AutoSpeedX
					? std::clamp(progress, layer.Description.SpeedX, layer.Description.AutoSpeedX)
					: (layer.Description.SpeedX + layer.Description.AutoSpeedX) * 0.5f);
				xt = progress
					* ((layer.LayoutSize.X * TileSet::DefaultTileSize) - HardcodedOffset)
					+ loX;
				break;
			}
			default:
				xt = TranslateCoordinate(x1, layer.Description.SpeedX, loX, cullingRect.W, false);
				break;
		}
		switch (layer.Description.SpeedModelY) {
			case LayerSpeedModel::AlwaysOnTop:
				yt = -HardcodedOffset;
				break;
			case LayerSpeedModel::FitLevel: {
				float progress = (float)viewCenter.Y / (_layers[_sprLayerIndex].LayoutSize.Y * TileSet::DefaultTileSize);
				yt = std::clamp(progress, 0.0f, 1.0f)
					* ((layer.LayoutSize.Y * TileSet::DefaultTileSize) - cullingRect.H + HardcodedOffset)
					+ loY;
				break;
			}
			case LayerSpeedModel::SpeedMultipliers: {
				float progress = (float)viewCenter.Y / (_layers[_sprLayerIndex].LayoutSize.Y * TileSet::DefaultTileSize);
				progress = (layer.Description.SpeedY < layer.Description.AutoSpeedY
					? std::clamp(progress, layer.Description.SpeedY, layer.Description.AutoSpeedY)
					: (layer.Description.SpeedY + layer.Description.AutoSpeedY) * 0.5f);
				yt = progress
					* ((layer.LayoutSize.Y * TileSet::DefaultTileSize) - HardcodedOffset)
					+ loY;
				break;
			}
			default:
				// TODO: Some levels looks better with these adjustments
				/*if (speedY < 1.0f) {
					speedY = powf(speedY, 1.06f);
				} else if (speedY > 1.0f) {
					speedY = powf(speedY, 0.996f);
				}*/

				yt = TranslateCoordinate(y1, layer.Description.SpeedY, loY, cullingRect.H, true);
				break;
		}
		return Vector2f(xt, yt);
	}

	float TileMap::TranslateCoordinate(float coordinate, float speed, float offset, std::int32_t viewSize, bool isY)
	{
		std::int32_t alignment = ((isY ? (viewSize - 200) : (viewSize - 320)) / 2) + HardcodedOffset;
		return (coordinate * speed + offset + alignment * (speed - 1.0f));
	}

	RenderCommand* TileMap::RentRenderCommand(LayerRendererType type, bool indexed, TileCommandUniforms** uniforms)
	{
		RenderCommand* command;
		bool freshSlot = false;
		if (_renderCommandsCount < _renderCommands.size()) {
			command = _renderCommands[_renderCommandsCount].get();
			_renderCommandsCount++;
		} else {
			command = _renderCommands.emplace_back(std::make_unique<RenderCommand>()).get();
			_renderCommandsCount++;
			command->GetMaterial().SetBlendingEnabled(true);
			freshSlot = true;
		}
		// Pool slots persist across frames and DrawLayer's opaque-tile fast path may have hinted a slot's
		// content opaque; reset that on every rent (the tile path re-hints below when it still applies)
		command->GetMaterial().SetOpaqueContentHint(false);
		const std::int32_t slot = _renderCommandsCount - 1;
		if (_renderCommandUniforms.size() < _renderCommands.size()) {
			_renderCommandUniforms.resize(_renderCommands.size());
		}

		bool shaderChanged;
		switch (type) {
			case LayerRendererType::Solid: shaderChanged = command->GetMaterial().SetShaderProgramType(Material::ShaderProgramType::SpriteNoTexture); break;
			case LayerRendererType::Tinted: shaderChanged = command->GetMaterial().SetShader(ContentResolver::Get().GetShader(indexed ? PrecompiledShader::TintedPalette : PrecompiledShader::Tinted)); break;
			case LayerRendererType::Sky: shaderChanged = command->GetMaterial().SetShader(ContentResolver::Get().GetShader(PreferencesCache::BackgroundDithering ? PrecompiledShader::TexturedBackgroundDither : PrecompiledShader::TexturedBackground)); break;
			case LayerRendererType::Circle: shaderChanged = command->GetMaterial().SetShader(ContentResolver::Get().GetShader(PreferencesCache::BackgroundDithering ? PrecompiledShader::TexturedBackgroundCircleDither : PrecompiledShader::TexturedBackgroundCircle)); break;
			default: shaderChanged = (indexed
				? command->GetMaterial().SetShader(ContentResolver::Get().GetShader(PrecompiledShader::PaletteRemap))
				: command->GetMaterial().SetShaderProgramType(Material::ShaderProgramType::Sprite)); break;
		}
		if (shaderChanged) {
			command->GetMaterial().ReserveUniformsDataMemory();
			command->GetGeometry().SetDrawParameters(PrimitiveType::TriangleStrip, 0, 4);

			auto* textureUniform = command->GetMaterial().Uniform(Material::TextureUniformName);
			if (textureUniform && textureUniform->GetIntValue(0) != 0) {
				textureUniform->SetIntValue(0); // GL_TEXTURE0
			}
			// Palette shaders (PaletteRemap / TintedPalette) sample the shared palette texture on unit 1
			auto* paletteUniform = command->GetMaterial().Uniform("uTexturePalette");
			if (paletteUniform != nullptr) {
				paletteUniform->SetIntValue(1); // GL_TEXTURE1
			}
		}

		// The block caches - and so these pointers - are only rebuilt by a shader change, so the
		// by-name lookups run once per pool slot instead of once per tile. The refresh runs even when
		// the caller doesn't ask for the uniforms: a shader change rebuilds the instance block, and a
		// later rent of this slot with an unchanged shader must not hand out pointers into the old one
		TileCommandUniforms& cached = _renderCommandUniforms[slot];
		if (shaderChanged || freshSlot) {
			auto* instanceBlock = command->GetInstanceBlock();
			cached.TexRect = (instanceBlock != nullptr ? instanceBlock->GetUniform(Material::TexRectUniformName) : nullptr);
			cached.SpriteSize = (instanceBlock != nullptr ? instanceBlock->GetUniform(Material::SpriteSizeUniformName) : nullptr);
			cached.Color = (instanceBlock != nullptr ? instanceBlock->GetUniform(Material::ColorUniformName) : nullptr);
			cached.PaletteOffset = (instanceBlock != nullptr ? instanceBlock->GetUniform(Material::PaletteOffsetUniformName) : nullptr);
		}
		if (uniforms != nullptr) {
			*uniforms = &cached;
		}

		return command;
	}

#if defined(TILEMAP_USE_SINGLE_DRAW)
	void TileMap::AppendTileQuad(SmallVector<float, 0>& vertices, float x, float y, float size,
		float texScaleX, float texBiasX, float texScaleY, float texBiasY, float alpha)
	{
		// UVs at the quad corners: u = px * texScaleX + texBiasX (px in {0,1}), same for v. Any flip is already
		// folded into the scale/bias by the caller.
		float u0 = texBiasX, v0 = texBiasY;
		float u1 = texScaleX + texBiasX, v1 = texScaleY + texBiasY;
		float xr = x + size, yr = y + size;

		// Two triangles, 8 floats per vertex: position.xy, texcoords.uv, color.rgba (white * per-tile alpha; the
		// layer tint is applied via the command's instance color in EmitMesh)
		std::size_t base = vertices.size();
		// Every float is written below, so the zero-initialization resize() would do first is wasted work
		vertices.resize_for_overwrite(base + FloatsPerQuad);
		float* v = vertices.data() + base;
		auto put = [&](float px, float py, float pu, float pv) {
			*v++ = px; *v++ = py; *v++ = pu; *v++ = pv;
			*v++ = 1.0f; *v++ = 1.0f; *v++ = 1.0f; *v++ = alpha;
		};
		// The four corners in the order of the shared quad index pattern
		put(x,  y,  u0, v0);
		put(xr, y,  u1, v0);
		put(xr, yr, u1, v1);
		put(x,  yr, u0, v1);
	}

	std::int32_t TileMap::RentMeshVertices()
	{
		if (_meshVerticesCount >= (std::int32_t)_meshVertices.size()) {
			_meshVertices.emplace_back();
		}
		std::int32_t verticesIndex = _meshVerticesCount++;
		_meshVertices[verticesIndex].clear();
		return verticesIndex;
	}

	void TileMap::AppendDebrisQuad(SmallVector<float, 0>& vertices, const DestructibleDebris& debris)
	{
		// The sprite shader would have built this quad from the particle's model matrix: a unit quad scaled by
		// Size, rotated around the centre of the drawn area and translated to Pos. The mesh stream is in world
		// space, so the same Translation * RotationZ * Scaling * Translation is folded into the four corners here
		// - which is the whole point, as it costs less than the three 4x4 multiplies the chain used to.
		const float c = std::cos(debris.Angle);
		const float s = std::sin(debris.Angle);
		const float ns = std::sin(-debris.Angle);	// Never "-s", see the note in Matrix4x4::RotationZ()
		const float xx = c * debris.Scale, xy = s * debris.Scale;
		const float yx = ns * debris.Scale, yy = c * debris.Scale;
		// Local extent of the quad before the rotation, centred on the drawn area (see GetFrameOffset())
		const float localX = debris.FrameOffset.X - debris.Size.X * 0.5f;
		const float localY = debris.FrameOffset.Y - debris.Size.Y * 0.5f;
		// One corner plus the two rotated edge vectors, so the remaining three corners are additions
		const float x0 = debris.Pos.X + xx * localX + yx * localY;
		const float y0 = debris.Pos.Y + xy * localX + yy * localY;
		const float ex = xx * debris.Size.X, ey = xy * debris.Size.X;
		const float fx = yx * debris.Size.Y, fy = yy * debris.Size.Y;

		// UVs at the quad corners, exactly as the sprite vertex stage maps them: u = px * texScaleX + texBiasX
		const float u0 = debris.TexBiasX, v0 = debris.TexBiasY;
		const float u1 = debris.TexScaleX + debris.TexBiasX, v1 = debris.TexScaleY + debris.TexBiasY;

		// Same 8-float layout and same corner order as AppendTileQuad(), so a particle is still recognized as
		// a quad by the backends that fold the two triangles back into one four-vertex strip
		std::size_t base = vertices.size();
		vertices.resize_for_overwrite(base + FloatsPerQuad);
		float* v = vertices.data() + base;
		auto put = [&](float px, float py, float pu, float pv) {
			*v++ = px; *v++ = py; *v++ = pu; *v++ = pv;
			*v++ = 1.0f; *v++ = 1.0f; *v++ = 1.0f; *v++ = debris.Alpha;
		};
		put(x0,           y0,           u0, v0);
		put(x0 + ex,      y0 + ey,      u1, v0);
		put(x0 + ex + fx, y0 + ey + fy, u1, v1);
		put(x0 + fx,      y0 + fy,      u0, v1);
	}

	void TileMap::EmitMesh(RenderQueue& renderQueue, SmallVector<float, 0>& vertices, const Texture& texture, bool indexed,
		std::uint16_t paletteOffset, const Vector4f& color, std::uint16_t depth, RenderCommand::Type type, bool additiveBlending)
	{
		// Cap quads per command to what one draw can actually reach through the shared streaming buffers, queried
		// at runtime from the buffer manager (same source RenderBatcher uses) instead of a fixed size - so it
		// adapts to the configured buffer sizes rather than assuming 64 KB. Counting in quads is what puts the
		// chunk boundaries on quad boundaries, whichever form a quad takes.
		const std::uint32_t maxQuadsPerChunk = RenderResources::GetMaxQuadsPerDraw(FloatsPerVertex);
		const std::uint16_t* quadIndices = RenderResources::GetQuadIndices();

		std::uint32_t totalQuads = (std::uint32_t)(vertices.size() / FloatsPerQuad);
		for (std::uint32_t firstQuad = 0; firstQuad < totalQuads; firstQuad += maxQuadsPerChunk) {
			std::uint32_t count = std::min(maxQuadsPerChunk, totalQuads - firstQuad);

			if (_meshCommandCount >= (std::int32_t)_meshCommands.size()) {
				auto& newCommand = _meshCommands.emplace_back(std::make_unique<RenderCommand>());
				newCommand->GetMaterial().SetBlendingEnabled(true);
			}
			RenderCommand* command = _meshCommands[_meshCommandCount++].get();

			command->SetType(type);
			command->GetMaterial().SetBlendingFactors(BlendingFactor::SrcAlpha,
				additiveBlending ? BlendingFactor::One : BlendingFactor::OneMinusSrcAlpha);

			bool shaderChanged = command->GetMaterial().SetShader(ContentResolver::Get().GetShader(
				indexed ? PrecompiledShader::TileMapMeshPalette : PrecompiledShader::TileMapMesh));
			if (shaderChanged) {
				command->GetMaterial().ReserveUniformsDataMemory();

				auto* textureUniform = command->GetMaterial().Uniform(Material::TextureUniformName);
				if (textureUniform != nullptr && textureUniform->GetIntValue(0) != 0) {
					textureUniform->SetIntValue(0); // GL_TEXTURE0
				}
				// Palette shaders sample the shared palette texture on unit 1
				auto* paletteUniform = command->GetMaterial().Uniform("uTexturePalette");
				if (paletteUniform != nullptr) {
					paletteUniform->SetIntValue(1); // GL_TEXTURE1
				}
			}

			// The mesh-wide tint goes in the instance color; the per-vertex color carries each quad's own alpha
			auto instanceBlock = command->GetInstanceBlock();
			instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(color.Data());

			auto& geometry = command->GetGeometry();
			geometry.SetElementsPerVertex(FloatsPerVertex);
			geometry.SetHostVertexPointer(vertices.data() + firstQuad * FloatsPerQuad);
			// Indices count from the chunk's own first vertex, which the base vertex of the draw supplies, so
			// every chunk reads the shared array from its start
			geometry.SetIndexCount(count * RenderResources::IndicesPerQuad);
			geometry.SetHostIndexPointer(quadIndices);
			geometry.SetDrawParameters(PrimitiveType::Triangles, 0, count * VerticesPerQuad);

			// Vertex positions are already in world space, so the model matrix is identity
			command->SetTransformation(Matrix4x4f::Translation(0.0f, 0.0f, 0.0f));
			command->SetLayer(depth);
			// Binds diffuse on unit 0 and, when the mesh is recolored at draw time, the palette on unit 1
			ContentResolver::Get().BindSpritePalette(*command, texture, indexed, paletteOffset);

			renderQueue.AddCommand(command);
		}
	}
#endif

	void TileMap::AddTileSet(StringView tileSetPath, std::uint16_t offset, std::uint16_t count, const std::uint8_t* paletteRemapping)
	{
		auto& tileSetPart = _tileSets.emplace_back();
		tileSetPart.Data = ContentResolver::Get().RequestTileSet(tileSetPath, 0, false, paletteRemapping);
		tileSetPart.Offset = offset;
		tileSetPart.Count = count;
		if (paletteRemapping != nullptr) {
			tileSetPart.Remapping.assign(paletteRemapping, paletteRemapping + 256);
		}

		if (tileSetPart.Data == nullptr) {
			LOGE("Cannot load extra tileset \"{}\"", tileSetPath);
		}
	}

	void TileMap::ReadLayerConfiguration(Stream& s)
	{
		LayerType layerType = (LayerType)s.ReadValue<std::uint8_t>();
		std::uint16_t layerFlags = s.ReadValueAsLE<std::uint16_t>();

		if (layerType == LayerType::Sprite) {
			_sprLayerIndex = (std::int32_t)_layers.size();
		}

		TileMapLayer& newLayer = _layers.emplace_back();

		std::int32_t width = s.ReadValueAsLE<std::int32_t>();
		std::int32_t height = s.ReadValueAsLE<std::int32_t>();
		newLayer.LayoutSize = Vector2i(width, height);
		newLayer.Visible = ((layerFlags & 0x08) == 0x08);

		if (layerType != LayerType::Sprite) {
			std::uint8_t combinedSpeedModels = s.ReadValue<std::uint8_t>();
			newLayer.Description.SpeedModelX = (LayerSpeedModel)(combinedSpeedModels & 0x0f);
			newLayer.Description.SpeedModelY = (LayerSpeedModel)((combinedSpeedModels >> 4) & 0x0f);

			newLayer.Description.OffsetX = s.ReadValueAsLE<float>();
			newLayer.Description.OffsetY = s.ReadValueAsLE<float>();
			newLayer.Description.SpeedX = s.ReadValueAsLE<float>();
			newLayer.Description.SpeedY = s.ReadValueAsLE<float>();
			newLayer.Description.AutoSpeedX = s.ReadValueAsLE<float>();
			newLayer.Description.AutoSpeedY = s.ReadValueAsLE<float>();
			newLayer.Description.RepeatX = ((layerFlags & 0x01) == 0x01);
			newLayer.Description.RepeatY = ((layerFlags & 0x02) == 0x02);
			std::int16_t depth = s.ReadValueAsLE<std::int16_t>();
			newLayer.Description.Depth = (std::uint16_t)(ILevelHandler::MainPlaneZ - depth);
			newLayer.Description.UseInherentOffset = ((layerFlags & 0x04) == 0x04);

			newLayer.Description.RendererType = (LayerRendererType)s.ReadValue<std::uint8_t>();
			std::uint8_t r = s.ReadValue<std::uint8_t>();
			std::uint8_t g = s.ReadValue<std::uint8_t>();
			std::uint8_t b = s.ReadValue<std::uint8_t>();
			std::uint8_t a = s.ReadValue<std::uint8_t>();

			if (newLayer.Description.RendererType == LayerRendererType::Tinted) {
				// TODO: Tinted color is precomputed from palette here
				const std::uint32_t* palettes = ContentResolver::Get().GetPalettes();
				std::uint32_t color = palettes[r];
				newLayer.Description.Color = Vector4f((color & 0x000000ff) / 255.0f, ((color >> 8) & 0x000000ff) / 255.0f, ((color >> 16) & 0x000000ff) / 255.0f, a * ((color >> 24) & 0x000000ff) / (255.0f * 255.0f));
			} else {
				newLayer.Description.Color = Vector4f(r / 255.0f, g / 255.0f, b / 255.0f, a / 255.0f);

				if (newLayer.Description.RendererType >= LayerRendererType::Sky) {
					_texturedBackgroundLayer = (std::int32_t)_layers.size() - 1;
				}
			}
		} else {
			newLayer.Description.OffsetX = 0.0f;
			newLayer.Description.OffsetY = 0.0f;
			newLayer.Description.SpeedX = 1.0f;
			newLayer.Description.SpeedY = 1.0f;
			newLayer.Description.AutoSpeedX = 0.0f;
			newLayer.Description.AutoSpeedY = 0.0f;
			newLayer.Description.RepeatX = false;
			newLayer.Description.RepeatY = false;
			newLayer.Description.Depth = (std::uint16_t)(ILevelHandler::MainPlaneZ - 50);
			newLayer.Description.UseInherentOffset = false;
			newLayer.Description.SpeedModelX = LayerSpeedModel::Default;
			newLayer.Description.SpeedModelY = LayerSpeedModel::Default;

			newLayer.Description.RendererType = LayerRendererType::Default;
			newLayer.Description.Color = Vector4f(1.0f, 1.0f, 1.0f, 1.0f);
		}

		newLayer.Layout = std::make_unique<LayerTile[]>(width * height);

		for (std::int32_t i = 0; i < (width * height); i++) {
			std::uint8_t tileFlags = s.ReadValue<std::uint8_t>();
			// A tile index is masked down to the tile set bound by the converter, so it always fits LayerTile::TileID
			std::uint16_t tileIdx = s.ReadValueAsLE<std::uint16_t>();

			std::uint8_t tileModifier = (std::uint8_t)(tileFlags >> 4);

			LayerTile& tile = newLayer.Layout[i];
			tile.TileID = tileIdx;
			tile.DestructAnimation = -1;

			tile.Flags = (LayerTileFlags)(tileFlags & 0x0f);

			if (tileModifier == 1 /*Translucent*/) {
				tile.Alpha = 192;
			} else if (tileModifier == 2 /*Invisible*/) {
				tile.Alpha = 0;
			} else {
				tile.Alpha = 255;
			}
		}
	}

	void TileMap::ReadAnimatedTiles(Stream& s)
	{
		_animatedTilesOffset = s.ReadValueAsLE<std::uint16_t>();

		std::int32_t count = s.ReadValueAsLE<std::uint16_t>();

		_animatedTiles.reserve(count);

		for (std::int32_t i = 0; i < count; i++) {
			std::uint8_t frameCount = s.ReadValue<std::uint8_t>();
			if (frameCount == 0) {
				continue;
			}

			AnimatedTile& animTile = _animatedTiles.emplace_back();

			// FrameDuration is multiplied by 16 before saving, so divide it here back
			animTile.FrameDuration = s.ReadValueAsLE<std::uint16_t>() / 16.0f;
			animTile.Delay = s.ReadValueAsLE<std::uint16_t>();
			animTile.DelayJitter = s.ReadValueAsLE<std::uint16_t>();

			animTile.IsPingPong = s.ReadValue<std::uint8_t>();
			animTile.PingPongDelay = s.ReadValueAsLE<std::uint16_t>();

			for (std::int32_t j = 0; j < frameCount; j++) {
				auto& frame = animTile.Tiles.emplace_back();
				// TODO: flags
				/*std::uint8_t flag =*/ s.ReadValue<std::uint8_t>();
				frame.TileID = s.ReadValueAsLE<std::uint16_t>();
			}
		}
	}

	void TileMap::SetTileEventFlags(std::int32_t x, std::int32_t y, EventType tileEvent, std::uint8_t* tileParams)
	{
		auto& tile = _layers[_sprLayerIndex].Layout[x + y * _layers[_sprLayerIndex].LayoutSize.X];

		switch (tileEvent) {
			case EventType::ModifierOneWay:
				tile.Flags |= LayerTileFlags::OneWay;
				break;
			case EventType::ModifierVine:
				tile.HasSuspendType = SuspendType::Vine;
				break;
			case EventType::ModifierHook:
				tile.HasSuspendType = SuspendType::Hook;
				break;
			case EventType::SceneryDestruct:
				SetTileDestructibleEventParams(tile, TileDestructType::Weapon, tileParams[0] | (tileParams[1] << 8));
				break;
			case EventType::SceneryDestructButtstomp:
				SetTileDestructibleEventParams(tile, TileDestructType::Special, tileParams[0]);
				break;
			case EventType::TriggerArea:
				SetTileDestructibleEventParams(tile, TileDestructType::Trigger, tileParams[0]);
				break;
			case EventType::SceneryDestructSpeed:
				SetTileDestructibleEventParams(tile, TileDestructType::Speed, tileParams[0]);
				break;
			case EventType::SceneryCollapse:
				// TODO: Framerate (tileParams[1]) not used
				SetTileDestructibleEventParams(tile, TileDestructType::Collapse, tileParams[0]);
				break;
		}
	}

	void TileMap::ResetTileEventFlags(std::int32_t x, std::int32_t y)
	{
		auto& tile = _layers[_sprLayerIndex].Layout[x + y * _layers[_sprLayerIndex].LayoutSize.X];
		tile.Flags &= ~LayerTileFlags::OneWay;
		tile.HasSuspendType = SuspendType::None;
		tile.DestructType = TileDestructType::None;
	}

	void TileMap::SetTileAlpha(std::int32_t tileId, std::uint8_t alpha)
	{
		for (auto& layer : _layers) {
			std::int32_t count = layer.LayoutSize.X * layer.LayoutSize.Y;
			for (std::int32_t i = 0; i < count; i++) {
				if (layer.Layout[i].TileID == tileId) {
					layer.Layout[i].Alpha = alpha;
				}
			}
		}
	}

	/** @brief Overrides the diffuse texture of the specified tile */
	bool TileMap::OverrideTileDiffuse(std::int32_t tileId, StaticArrayView<(TileSet::DefaultTileSize + 2) * (TileSet::DefaultTileSize + 2), std::uint32_t> tileDiffuse)
	{
		TileSet* tileSet = ResolveTileSet(tileId);
		if (tileSet == nullptr) {
			return false;
		}

		// Remembered so PruneTilesetAtlas() knows this atlas carries patched-in tiles it must not rebuild away
		_tilesOverridden = true;
		return tileSet->OverrideTileDiffuse(tileId, tileDiffuse);
	}

	std::int32_t TileMap::GetTotalTileCount() const
	{
		std::int32_t total = 0;
		for (const auto& part : _tileSets) {
			total += part.Count;
		}
		return total;
	}

	std::int32_t TileMap::GetMainTileCount() const
	{
		return (_tileSets.empty() ? 0 : _tileSets[0].Count);
	}

	bool TileMap::SetTilePicture(std::int32_t tileId, const std::uint8_t* pixels)
	{
		if (tileId < 0 || tileId >= GetTotalTileCount()) {
			return false;
		}
		_tilePictures[tileId].assign(pixels, pixels + TileSet::DefaultTileSize * TileSet::DefaultTileSize);
		return true;
	}

	bool TileMap::PaintTile(std::int32_t tileId, const std::uint8_t* pixels)
	{
		if (!SetTilePicture(tileId, pixels)) {
			return false;
		}
		if (!ContentResolver::Get().IsHeadless()) {
			constexpr std::int32_t Size = TileSet::DefaultTileSize;
			bool indexed = IsTileSetIndexed(tileId);
			std::uint32_t diffuse[(Size + 2) * (Size + 2)] = {};
			for (std::int32_t i = 0; i < Size * Size; i++) {
				std::uint8_t c = pixels[i];
				diffuse[(i / Size + 1) * (Size + 2) + i % Size + 1] = (indexed ? (std::uint32_t)c | (c != 0 ? 0xFF000000u : 0u) : (c != 0 ? ContentResolver::Get()._palettes[c] : 0u));
			}
			ContentResolver::ExpandTileDiffuse((std::uint8_t*)diffuse, Size + 2, 4);
			OverrideTileDiffuse(tileId, diffuse);
		}
		return true;
	}

	void TileMap::SetCustomTexture(std::int32_t layerIndex, const std::uint8_t* pixels)
	{
		if (pixels == nullptr) {
			_layerPictures.erase(layerIndex);
			if (layerIndex == _customTextureLayer) {
				_customTextureLayer = -1;
				_customTexture = nullptr;
			}
			return;
		}
		if (layerIndex < 0 || layerIndex >= (std::int32_t)_layers.size()) {
			return;
		}

		auto& picture = _layerPictures[layerIndex];
		if (picture == nullptr) {
			picture = std::make_unique<std::uint8_t[]>(256 * 256);
		}
		std::memcpy(picture.get(), pixels, 256 * 256);

		// Only one layer is drawn as a textured background, so one picture is kept
		_customTextureLayer = layerIndex;
		if (ContentResolver::Get().IsHeadless()) {
			return;
		}

		constexpr std::int32_t Size = 256;
		// In the palette of the time, every index opaque (the 8-bit game draws index 0 as its colour too)
		std::unique_ptr<std::uint32_t[]> texels = std::make_unique<std::uint32_t[]>(Size * Size);
		auto palette = ContentResolver::Get().GetPalettes();
		for (std::int32_t i = 0; i < Size * Size; i++) {
			texels[i] = (palette[pixels[i]] & 0x00FFFFFFu) | 0xFF000000u;
		}
		if (_customTexture == nullptr) {
			_customTexture = std::make_unique<Texture>("CustomTexture", Texture::Format::RGBA8, Size, Size);
			_customTexture->SetMagFiltering(SamplerFilter::Linear);
			_customTexture->SetWrap(SamplerWrapping::Repeat);
		}
		_customTexture->LoadFromTexels((std::uint8_t*)texels.get(), 0, 0, Size, Size);
	}

	void TileMap::GetLayerPicture(std::int32_t layerIndex, std::uint8_t* pixels)
	{
		constexpr std::int32_t Size = 256;
		constexpr std::int32_t TileSize = TileSet::DefaultTileSize;
		if (auto it = _layerPictures.find(layerIndex); it != _layerPictures.end()) {
			std::memcpy(pixels, it->second.get(), Size * Size);
			return;
		}

		// TEXTURE::FROMTILES: the first 8x8 tiles of the layer
		std::memset(pixels, 0, Size * Size);
		if (layerIndex < 0 || layerIndex >= (std::int32_t)_layers.size()) {
			return;
		}
		auto& layer = _layers[layerIndex];
		std::uint8_t tile[TileSize * TileSize];
		for (std::int32_t ty = 0; ty < 8 && ty < layer.LayoutSize.Y; ty++) {
			for (std::int32_t tx = 0; tx < 8 && tx < layer.LayoutSize.X; tx++) {
				const LayerTile& t = layer.Layout[tx + ty * layer.LayoutSize.X];
				std::int32_t tileId = ResolveTileID(t);
				if (tileId == 0) {
					continue;
				}
				GetTilePicture(tileId, tile);
				bool flipX = ((t.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX);
				bool flipY = ((t.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY);
				for (std::int32_t y = 0; y < TileSize; y++) {
					std::int32_t sy = (flipY ? TileSize - 1 - y : y);
					for (std::int32_t x = 0; x < TileSize; x++) {
						std::int32_t sx = (flipX ? TileSize - 1 - x : x);
						pixels[(ty * TileSize + y) * Size + tx * TileSize + x] = tile[sy * TileSize + sx];
					}
				}
			}
		}
	}

	bool TileMap::GetTextureView(const TileMapLayer& layer, const Rectf& cullingRect, float x, float y, TextureView& view) const
	{
		// As JJ2+ 6.6d (plus.dll 0x10227b90): the full screen surfaces are the whole view. The inner ones, along an axis
		// the layer does not repeat on, are where the layer is in the view: INNERWINDOW as that part of the view,
		// INNERLAYER as that part of a view the size of the layer (from its edge)
		std::int32_t viewSize[2] = { (std::int32_t)cullingRect.W, (std::int32_t)cullingRect.H };
		std::int32_t position[2] = { (std::int32_t)std::floor(x), (std::int32_t)std::floor(y) };
		bool repeats[2] = { layer.Description.RepeatX, layer.Description.RepeatY };
		std::int32_t layerSize[2] = { layer.LayoutSize.X * TileSet::DefaultTileSize, layer.LayoutSize.Y * TileSet::DefaultTileSize };
		std::int32_t start[2], size[2], virtualSize[2], offset[2];
		for (std::int32_t axis = 0; axis < 2; axis++) {
			if (layer.Texture.Surface < 3 || repeats[axis]) {
				start[axis] = 0;
				size[axis] = virtualSize[axis] = viewSize[axis];
				offset[axis] = 0;
				continue;
			}
			std::int32_t edge = -position[axis];
			start[axis] = std::max(edge, 0);
			size[axis] = std::min(std::min(edge, 0) + layerSize[axis], viewSize[axis] - start[axis]);
			if (size[axis] < 1) {
				return false;
			}
			if (layer.Texture.Surface == 3) {
				virtualSize[axis] = viewSize[axis];
				offset[axis] = start[axis];
			} else {
				virtualSize[axis] = layerSize[axis];
				offset[axis] = -std::min(edge, 0);
			}
		}
		view.X = start[0]; view.Y = start[1];
		view.Width = size[0]; view.Height = size[1];
		view.VirtualWidth = virtualSize[0]; view.VirtualHeight = virtualSize[1];
		view.OffsetX = offset[0]; view.OffsetY = offset[1];
		return (view.Width > 0 && view.Height > 0);
	}

	void TileMap::DrawWaveLayer(RenderQueue& renderQueue, TileMapLayer& layer, const Rectf& cullingRect, const TextureView& view, float x, float y)
	{
		constexpr std::int32_t Size = 256;
		std::int32_t layerIndex = (std::int32_t)(&layer - _layers.data());
		if (ContentResolver::Get().IsHeadless()) {
			return;
		}

		// As JJ2+ 6.6d (plus.dll 0x10228370): the picture moved row by row and column by column along sine waves,
		// in whole pixels, then repeated over the view
		std::unique_ptr<std::uint8_t[]> src = std::make_unique<std::uint8_t[]>(Size * Size);
		GetLayerPicture(layerIndex, src.get());

		const LayerTexture& t = layer.Texture;
		std::int32_t phase = (std::int32_t)(std::int8_t)t.Blue * t.Ticks;
		std::int32_t phaseY = (t.Option ? -phase : phase);
		std::int32_t dy[Size];
		for (std::int32_t i = 0; i < Size; i++) {
			std::int32_t s = Sin1024((i * 1024) / (t.Green + 1) + phaseY);
			dy[i] = (t.Green == 0 ? 0 : (std::int32_t)((float)(s >> 1) * t.ParamY));
		}
		auto palette = ContentResolver::Get().GetPalettes();
		std::unique_ptr<std::uint32_t[]> texels = std::make_unique<std::uint32_t[]>(Size * Size);
		for (std::int32_t row = 0; row < Size; row++) {
			std::int32_t s = Sin1024((row * 1024) / (t.Red + 1) + phase + 256);
			std::int32_t dx = (t.Red == 0 ? 0 : (std::int32_t)((float)(s >> 9) * t.ParamX));
			for (std::int32_t col = 0; col < Size; col++) {
				std::uint8_t c = src[((dy[col] + row * 256) & 0xFF00) | ((dx + col) & 0xFF)];
				texels[row * Size + col] = (palette[c] & 0x00FFFFFFu) | 0xFF000000u;
			}
		}

		auto& target = _waveTextures[layerIndex];
		if (target == nullptr) {
			target = std::make_unique<Texture>("WaveTexture", Texture::Format::RGBA8, Size, Size);
			target->SetMinFiltering(SamplerFilter::Nearest);
			target->SetMagFiltering(SamplerFilter::Nearest);
			target->SetWrap(SamplerWrapping::Repeat);
		}
		target->LoadFromTexels((std::uint8_t*)texels.get(), 0, 0, Size, Size);

		// Whole pixels of the picture, as the game draws them (from the part of the view drawn)
		float startX = std::floor(x) + (float)view.OffsetX, startY = std::floor(y) + (float)view.OffsetY;
		float width = (float)view.Width, height = (float)view.Height;
		auto* command = RentRenderCommand(LayerRendererType::Default);
		auto* instanceBlock = command->GetInstanceBlock();
		instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(width / Size, startX / Size, height / Size, startY / Size);
		instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue(width, height);
		instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf::White.Data());
		command->SetTransformation(Matrix4x4f::Translation(cullingRect.X + (float)view.X, cullingRect.Y + (float)view.Y, 0.0f));
		command->SetLayer(layer.Description.Depth);
		command->GetMaterial().SetTexture(*target);
		renderQueue.AddCommand(command);
	}

	namespace
	{
		// JJ2+ 6.6d `TEXTURE::REFLECTION` (plus.dll 0x101f36c0, rows 0x102010f0), per pixel of the rows below the line,
		// in the engine's shader language, compiled when first needed; uParams: line, distance + 32, horizon x, blur;
		// uPosition: the layer position in texels, whether the scene copy is upside down
		const char ReflectionShaderSource[] =
		"program JJ2PlusReflection;\n"
		"\n"
		"shader_type canvas_item;\n"
		"precision highp;\n"
		"\n"
		"uniform sampler2D uBumpMap : texture_unit(1);\n"
		"uniform vec2 uViewSize;\n"
		"uniform vec4 uRect;\n"
		"uniform vec4 uParams;\n"
		"uniform vec4 uPosition;\n"
		"uniform vec4 uTint;\n"
		"\n"
		"float shiftOf(float r) {\n"
		"\tfloat s = 0.0;\n"
		"\tfloat i = r + 1.0;\n"
		"\tfor (int n = 0; n < 5; n++) {\n"
		"\t\tif (i < 16.0) {\n"
		"\t\t\ti *= 2.0;\n"
		"\t\t\ts += 1.0;\n"
		"\t\t}\n"
		"\t}\n"
		"\treturn s;\n"
		"}\n"
		"\n"
		"vec3 reflected(float x, float r, float s) {\n"
		"\tfloat L = uParams.x;\n"
		"\tfloat K = uParams.y;\n"
		"\tfloat cx = uParams.z;\n"
		"\tif (L < 1.0) {\n"
		"\t\treturn vec3(0.0);\n"
		"\t}\n"
		"\tfloat tx = mod(floor(uPosition.x + ((cx - cx * K) + x * K) / (K + r)), 256.0);\n"
		"\tfloat ty = mod(floor(uPosition.y + floor(r * K * 8.0 / (K + r) * 65536.0) / 65536.0), 256.0);\n"
		"\tvec2 d = floor(texture(uBumpMap, (vec2(tx, ty) + 0.5) / 256.0).rg * 255.0 + 0.5) - 128.0;\n"
		"\tfloat scale = exp2(s);\n"
		"\td = floor(d / scale);\n"
		"\tfloat sx = uRect.x + clamp(x + d.x, 0.0, uRect.z - 1.0);\n"
		"\tfloat up = clamp(r + d.y, 1.0, L);\n"
		"\tfloat sy = uRect.y + L - up;\n"
		"\tif (uPosition.z > 0.5) {\n"
		"\t\tsy = uViewSize.y - 1.0 - sy;\n"
		"\t}\n"
		"\treturn texture(TEXTURE, (vec2(sx, sy) + 0.5) / uViewSize).rgb;\n"
		"}\n"
		"\n"
		"void fragment() {\n"
		"\tfloat L = uParams.x;\n"
		"\tfloat x = floor(UV.x * uRect.z);\n"
		"\tfloat r = floor(UV.y * (uRect.w - max(L, 0.0)));\n"
		"\tfloat s = shiftOf(r);\n"
		"\tvec3 c = reflected(x, r, s);\n"
		"\tif (uParams.w > 0.5 && x > 0.0 && x < uRect.z - 1.0) {\n"
		"\t\tc = reflected(x - 1.0, r, s) * 0.25 + c * 0.5 + reflected(x + 1.0, r, s) * 0.25;\n"
		"\t}\n"
		"\tCOLOR = vec4(mix(c, uTint.rgb, uTint.a), 1.0);\n"
		"}\n"
		"\n";

		Shader* GetReflectionShader()
		{
			static std::unique_ptr<Shader> shader;
			static bool tried = false;
			if (!tried) {
				tried = true;
				ShaderCompiler::RuntimeProgram program;
				ShaderCompiler::Diagnostic diag;
				ShaderCompiler::FileReader reader = [](StringView, String&) { return false; };
				if (!ShaderCompiler::CompileRuntimeProgram(ReflectionShaderSource, {}, reader, program, diag)) {
					LOGW("Reflection shader: line {}: {}", diag.Line, diag.Message.data());
					return nullptr;
				}
				const ShaderCompiler::Program& view = program.GetView();
				auto s = std::make_unique<Shader>();
				if (!s->LoadFromMemory("JJ2PlusReflection", Shader::Introspection::Enabled, view.Variants[0])) {
					LOGW("Reflection shader cannot be loaded");
					return nullptr;
				}
				shader = std::move(s);
			}
			return shader.get();
		}
	}

	void TileMap::DrawReflectionLayer(RenderQueue& renderQueue, TileMapLayer& layer, const Rectf& cullingRect, const TextureView& view, float x, float y)
	{
		constexpr std::int32_t Size = 256;
		std::int32_t layerIndex = (std::int32_t)(&layer - _layers.data());
		std::int32_t width = (std::int32_t)cullingRect.W, height = (std::int32_t)cullingRect.H;
		const LayerTexture& t = layer.Texture;
		// (the line is in the whole of the view the part drawn is of, then counted from the part's top; the rows below
		// it reflect what is above it on the screen)
		std::int32_t line = (std::int32_t)((float)view.VirtualHeight * t.ParamY + 0.5f - (float)view.OffsetY);
		if (ContentResolver::Get().IsHeadless() || width <= 0 || view.Width <= 0 || line >= view.Height) {
			return;
		}
#if defined(WITH_RHI_GL)
		Shader* shader = GetReflectionShader();
		if (shader == nullptr) {
			return;
		}

		// The bump map of the picture (0x10228c30, scaled by 0x10228800): per texel the differences of the texels
		// k to each side, k the smaller the rougher the picture, times distortion / 32
		std::unique_ptr<std::uint8_t[]> src = std::make_unique<std::uint8_t[]>(Size * Size);
		GetLayerPicture(layerIndex, src.get());
		auto at = [&](std::int32_t px, std::int32_t py) -> std::int32_t { return src[(py & 0xFF) * Size + (px & 0xFF)]; };
		std::int64_t rough = 0;
		for (std::int32_t py = 0; py < Size; py++) {
			for (std::int32_t px = 0; px < Size; px++) {
				rough += std::abs(at(px, py) - at(px + 1, py)) + (at(px, py) != at(px, py + 1) ? 1 : 0);
			}
		}
		std::int32_t k = (rough == 0 ? 0 : (std::int32_t)std::clamp<std::int64_t>(0x80000 / rough, 1, 64));
		std::int32_t distortion = t.Blue;
		std::unique_ptr<std::uint32_t[]> map = std::make_unique<std::uint32_t[]>(Size * Size);
		for (std::int32_t py = 0; py < Size; py++) {
			for (std::int32_t px = 0; px < Size; px++) {
				std::int32_t dx = std::clamp(at(px + k, py) - at(px - k, py), -127, 127);
				std::int32_t dy = std::clamp(at(px, py + k) - at(px, py - k), -127, 127);
				dx = std::clamp(dx * distortion / 32, -127, 127);
				dy = std::clamp(dy * distortion / 32, -127, 127);
				map[py * Size + px] = (std::uint32_t)(dx + 128) | ((std::uint32_t)(dy + 128) << 8) | 0xFF000000u;
			}
		}

		auto& state = _reflections[layerIndex];
		if (state.Command == nullptr) {
			state.Command = std::make_unique<RenderCommand>();
			state.Command->GetMaterial().SetBlendingEnabled(true);
			state.Command->GetMaterial().SetShader(shader);
			state.Command->GetMaterial().ReserveUniformsDataMemory();
			state.Command->GetGeometry().SetDrawParameters(PrimitiveType::TriangleStrip, 0, 4);
			if (auto* u = state.Command->GetMaterial().Uniform(Material::TextureUniformName)) {
				u->SetIntValue(0);
			}
			if (auto* u = state.Command->GetMaterial().Uniform("uBumpMap")) {
				u->SetIntValue(1);
			}
			state.BumpMap = std::make_unique<Texture>("ReflectionBumpMap", Texture::Format::RGBA8, Size, Size);
			state.BumpMap->SetMinFiltering(SamplerFilter::Nearest);
			state.BumpMap->SetMagFiltering(SamplerFilter::Nearest);
		}
		if (state.Scene == nullptr || state.Scene->GetWidth() != width || state.Scene->GetHeight() != height) {
			state.Scene = std::make_unique<Texture>("ReflectionScene", Texture::Format::RGBA8, width, height);
			state.Scene->SetMinFiltering(SamplerFilter::Nearest);
			state.Scene->SetMagFiltering(SamplerFilter::Nearest);
		}
		state.BumpMap->LoadFromTexels((std::uint8_t*)map.get(), 0, 0, Size, Size);

		std::int32_t top = std::max(line, 0);
		std::uint32_t tint = ContentResolver::Get().GetPalettes()[t.Fade];
		auto* command = state.Command.get();
		auto& material = command->GetMaterial();
		material.Uniform("uViewSize")->SetFloatValue((float)width, (float)height);
		material.Uniform("uRect")->SetFloatValue((float)view.X, (float)view.Y, (float)view.Width, (float)view.Height);
		material.Uniform("uParams")->SetFloatValue((float)line, (float)(t.Green + 32 + view.OffsetY), (float)(std::int32_t)((float)view.VirtualWidth * t.ParamX), t.Option ? 1.0f : 0.0f);
		// (16.16 fixed point, as JJ2+ has the position, in texels)
		material.Uniform("uPosition")->SetFloatValue((float)((std::int32_t)(std::int64_t)std::floor(x * 65536.0f)) / 65536.0f,
			(float)((std::int32_t)(std::int64_t)std::floor(y * 65536.0f)) / 65536.0f, 1.0f, 0.0f);
		material.Uniform("uTint")->SetFloatValue((tint & 0xFF) / 255.0f, ((tint >> 8) & 0xFF) / 255.0f, ((tint >> 16) & 0xFF) / 255.0f, t.Red / 255.0f);
		auto* instanceBlock = command->GetInstanceBlock();
		instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(1.0f, 0.0f, 1.0f, 0.0f);
		instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue((float)view.Width, (float)(view.Height - top));
		instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf::White.Data());
		command->SetTransformation(Matrix4x4f::Translation(cullingRect.X + (float)view.X, cullingRect.Y + (float)(view.Y + top), 0.0f));
		command->SetLayer(layer.Description.Depth);
		material.SetTexture(0, *state.Scene);
		material.SetTexture(1, *state.BumpMap);
		command->SetCopyBeforeIssue(state.Scene.get(), Recti(0, 0, width, height));
		renderQueue.AddCommand(command);
#endif
	}

	Texture* TileMap::GetScreenTexture(std::int32_t layerIndex, std::int32_t width, std::int32_t height)
	{
		auto& target = _screenTextures[layerIndex];
		if (target == nullptr || target->GetWidth() != width || target->GetHeight() != height) {
			target = std::make_unique<Texture>("ScreenTexture", Texture::Format::RGBA8, width, height);
			target->SetMinFiltering(SamplerFilter::Nearest);
			target->SetMagFiltering(SamplerFilter::Nearest);
		}
		return target.get();
	}

	void TileMap::BuildFadeColors(const LayerTexture& t, std::uint32_t* colors)
	{
		// 64 levels of the upper half of the palette, from the fade color to the color itself (0x101dcd00);
		// JJ2+ keeps the channels at 247 or below
		auto palette = ContentResolver::Get().GetPalettes();
		std::uint32_t fadeColor[3] = { t.Red, t.Green, t.Blue };
		for (std::int32_t level = 0; level < 64; level++) {
			for (std::int32_t i = 0; i < 128; i++) {
				std::uint32_t c = palette[128 + i], out = 0xFF000000u;
				for (std::int32_t ch = 0; ch < 3; ch++) {
					std::uint32_t v = ((c >> (ch * 8)) & 0xFF) * level + fadeColor[ch] * (63 - level);
					out |= (v >= 247 * 63 ? 247u : v / 63) << (ch * 8);
				}
				colors[level * 128 + i] = out;
			}
		}
	}

	void TileMap::DrawCylinderLayer(RenderQueue& renderQueue, TileMapLayer& layer, const Rectf& cullingRect, const TextureView& view, float x, float y)
	{
		constexpr std::int32_t Size = 256;
		std::int32_t layerIndex = (std::int32_t)(&layer - _layers.data());
		std::int32_t width = view.Width, height = view.Height;
		// (the rows and the fade go by the whole of the view the part drawn is of)
		std::int32_t viewWidth = view.VirtualWidth, viewHeight = view.VirtualHeight;
		if (ContentResolver::Get().IsHeadless() || width <= 0 || height <= 0 || viewWidth <= 0 || viewHeight <= 0) {
			return;
		}

		// As JJ2+ 6.6d in 16-bit color (plus.dll 0x101f1390, rows 0x10203fe0): each row is a line across the picture,
		// stretched the more the nearer it is to the horizon (the sine of its distance), at a fade level of its own
		const LayerTexture& t = layer.Texture;
		std::unique_ptr<std::uint8_t[]> src = std::make_unique<std::uint8_t[]>(Size * Size);
		GetLayerPicture(layerIndex, src.get());

		BuildRowFade(viewHeight);

		std::unique_ptr<std::uint32_t[]> colors = std::make_unique<std::uint32_t[]>(64 * 128);
		BuildFadeColors(t, colors.get());

		bool halfSize = t.Option;
		std::int32_t horizonY = (std::int32_t)((float)view.OffsetY - (float)viewHeight * t.ParamY);
		float horizonX = (float)viewWidth * t.ParamX - (float)view.OffsetX;
		// (16.16 fixed point, as JJ2+ has the position)
		std::int32_t startX = (std::int32_t)(std::int64_t)std::floor(x * 65536.0f) >> 6;
		std::int32_t startY = (std::int32_t)(std::int64_t)std::floor(y * 65536.0f) >> 8;
		std::unique_ptr<std::uint32_t[]> texels = std::make_unique<std::uint32_t[]>(width * height);
		for (std::int32_t row = 0; row < height; row++) {
			std::int32_t angle = (((horizonY + row) * 512) / viewHeight + 256) & 1023;
			std::int32_t u = (Sin1024(angle) << (halfSize ? 5 : 3)) + 0x100000;
			std::int32_t step = (std::int32_t)((std::uint32_t)std::abs(u) / (std::uint32_t)viewWidth);
			std::int32_t s = (std::int32_t)((std::uint32_t)startX - (std::uint32_t)(std::int32_t)((float)step * horizonX));
			std::int32_t line = (std::int32_t)(((std::uint32_t)(view.OffsetY + row) << (halfSize ? 17 : 16)) / (std::uint32_t)viewHeight) + startY;
			const std::uint8_t* srcRow = &src[line & 0xFF00];
			std::int32_t level = 63;
			if (t.Fade != 0) {
				std::int32_t i = std::clamp(horizonY + row + (viewHeight >> 1), 0, viewHeight - 1);
				level = 21 + (2 * _cylinderFade[i]) / 3;
			}
			const std::uint32_t* levelColors = &colors[level * 128];
			std::uint32_t* out = &texels[row * width];
			for (std::int32_t col = 0; col < width; col++) {
				// (the colors of the picture are taken from the upper half of the palette)
				out[col] = levelColors[srcRow[(s >> 12) & 0xFF] & 0x7F];
				s = (std::int32_t)((std::uint32_t)s + (std::uint32_t)step);
			}
		}

		Texture* target = GetScreenTexture(layerIndex, width, height);
		target->LoadFromTexels((std::uint8_t*)texels.get(), 0, 0, width, height);

		auto* command = RentRenderCommand(LayerRendererType::Default);
		auto* instanceBlock = command->GetInstanceBlock();
		instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(1.0f, 0.0f, 1.0f, 0.0f);
		instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue((float)width, (float)height);
		instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf::White.Data());
		command->SetTransformation(Matrix4x4f::Translation(cullingRect.X + (float)view.X, cullingRect.Y + (float)view.Y, 0.0f));
		command->SetLayer(layer.Description.Depth);
		command->GetMaterial().SetTexture(*target);
		renderQueue.AddCommand(command);
	}

	void TileMap::BuildRowFade(std::int32_t height)
	{
		// The fade levels (0x10225ee0): darkest at the horizon, none from a little way off
		if ((std::int32_t)_cylinderFade.size() != height) {
			_cylinderFade.assign(height, 0);
			std::int32_t level = 0x4D0;
			for (std::int32_t i = 0, j = height - 1; i <= j; i++, j--) {
				std::int64_t d = (std::int64_t)((height >> 1) - i) * 0x10000 / height;
				level = (std::int32_t)(((d * d * 77) >> 26) + level) / 2;
				_cylinderFade[i] = _cylinderFade[j] = (std::int16_t)std::min(level >> 3, 63);
			}
		}
	}

	void TileMap::DrawWarpHorizonLayer(RenderQueue& renderQueue, TileMapLayer& layer, const Rectf& cullingRect, const TextureView& view, float x, float y)
	{
		constexpr std::int32_t Size = 256;
		std::int32_t layerIndex = (std::int32_t)(&layer - _layers.data());
		std::int32_t width = view.Width, height = view.Height;
		// (the rows and the fade go by the whole of the view the part drawn is of)
		std::int32_t viewWidth = view.VirtualWidth, viewHeight = view.VirtualHeight;
		if (ContentResolver::Get().IsHeadless() || width <= 0 || height <= 0 || viewWidth <= 0 || viewHeight <= 0) {
			return;
		}

		// As JJ2+ 6.6d in 16-bit color (plus.dll 0x10226bc0 full screen and 0x10226320 legacy, which draw the same;
		// rows 0x102031f0): each row a line of the picture, the further from the horizon the nearer, so the narrower
		const LayerTexture& t = layer.Texture;
		std::unique_ptr<std::uint8_t[]> src = std::make_unique<std::uint8_t[]>(Size * Size);
		GetLayerPicture(layerIndex, src.get());
		BuildRowFade(viewHeight);
		std::unique_ptr<std::uint32_t[]> colors = std::make_unique<std::uint32_t[]>(64 * 128);
		BuildFadeColors(t, colors.get());

		std::int32_t horizon = -(std::int32_t)((float)view.OffsetY - (float)viewHeight * t.ParamY);
		float middle = (float)viewWidth * t.ParamX - (float)view.OffsetX;
		// (16.16 fixed point, as JJ2+ has the position: a texel a pixel)
		std::int32_t startX = (std::int32_t)(std::int64_t)std::floor(x * 65536.0f);
		std::int32_t startY = (std::int32_t)(std::int64_t)std::floor(y * 65536.0f);
		bool fade = (t.Fade != 0);
		std::unique_ptr<std::uint32_t[]> texels = std::make_unique<std::uint32_t[]>(width * height);
		for (std::int32_t row = 0; row < height; row++) {
			std::int32_t distance = row - horizon;
			std::int32_t step = 0x3C0000 / (std::abs(distance) + 8);
			std::int32_t level = 63;
			if (fade) {
				level = _cylinderFade[std::clamp((viewHeight >> 1) + distance, 0, viewHeight - 1)];
			}
			const std::uint32_t* levelColors = &colors[level * 128];
			std::int32_t s = (std::int32_t)((std::uint32_t)startX - (std::uint32_t)(std::int32_t)(middle * (float)step));
			std::int32_t line = (std::int32_t)((std::uint32_t)step * (std::uint32_t)distance * 32u + (std::uint32_t)startY);
			const std::uint8_t* srcRow = &src[(line >> 8) & 0xFF00];
			// A texel every 4 pixels, those between mixed from the two (JJ2+ adds a dither, for its 16-bit colors)
			std::int32_t quad = step * 4;
			std::uint32_t* out = &texels[row * width];
			for (std::int32_t block = 0; block * 32 < width; block++) {
				std::int32_t first = (std::int32_t)((std::uint32_t)s + (std::uint32_t)(block * step * 32)) >> 16;
				std::uint32_t samples[9];
				for (std::int32_t j = 0; j < 9; j++) {
					std::int32_t offset = (j == 0 ? 0 : (j * quad + 0x8000) >> 16);
					samples[j] = levelColors[srcRow[(first + offset) & 0xFF] & 0x7F];
				}
				for (std::int32_t i = 0; i < 32 && block * 32 + i < width; i++) {
					std::uint32_t a = samples[i >> 2], b = samples[(i >> 2) + 1], c = 0xFF000000u;
					for (std::int32_t ch = 0; ch < 24; ch += 8) {
						std::uint32_t ca = (a >> ch) & 0xFF, cb = (b >> ch) & 0xFF, half = (ca + cb) >> 1, v;
						switch (i & 3) {
							case 0: v = ca; break;
							case 1: v = (ca + half) >> 1; break;
							case 2: v = half; break;
							default: v = (half + cb) >> 1; break;
						}
						c |= v << ch;
					}
					out[block * 32 + i] = c;
				}
			}
		}

		// (not on an inner layer)
		if (t.Option && t.Surface != 4) {
			DrawWarpStars(texels.get(), view, cullingRect);
		}

		Texture* target = GetScreenTexture(layerIndex, width, height);
		target->LoadFromTexels((std::uint8_t*)texels.get(), 0, 0, width, height);

		auto* command = RentRenderCommand(LayerRendererType::Default);
		auto* instanceBlock = command->GetInstanceBlock();
		instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(1.0f, 0.0f, 1.0f, 0.0f);
		instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue((float)width, (float)height);
		instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf::White.Data());
		command->SetTransformation(Matrix4x4f::Translation(cullingRect.X + (float)view.X, cullingRect.Y + (float)view.Y, 0.0f));
		command->SetLayer(layer.Description.Depth);
		command->GetMaterial().SetTexture(*target);
		renderQueue.AddCommand(command);
	}

	void TileMap::DrawWarpStars(std::uint32_t* texels, const TextureView& view, const Rectf& cullingRect)
	{
		// (over the view, as JJ2+ has them on every surface; drawn only where the layer is, which JJ2+ does not do on
		// an inner window: it draws them over the whole view)
		std::int32_t width = (std::int32_t)cullingRect.W, height = (std::int32_t)cullingRect.H;
		// The stars (0x10227720, made by 0x10229120 for each view size): an eighth of the view's width of them, in the
		// rows the fade leaves lighter than 56, the brighter and slower the nearer the middle. JJ2+ takes them from the
		// game's random numbers; here they have their own, so the game's stay as they are (and the same in C++ and Rust)
		if (_warpStarsWidth != width || _warpStarsHeight != height) {
			_warpStarsWidth = width;
			_warpStarsHeight = height;
			std::int32_t top = 0, bottom = height - 1;
			for (std::int32_t i = 0, j = height - 1; i <= j; i++, j--) {
				if (_cylinderFade[i] > 55) {
					top = i + 1;
					bottom = j - 1;
				}
			}
			std::uint32_t seed = 0x2A5F3C71u;
			auto random = [&seed](std::uint32_t mask) {
				seed ^= seed << 13;
				seed ^= seed >> 17;
				seed ^= seed << 5;
				return seed & mask;
			};
			_warpStars.resize(width / 8);
			for (auto& star : _warpStars) {
				star.Y = top + (std::int32_t)(random(0x3FFF) % (std::uint32_t)std::max(bottom - top + 1, 1));
				std::int32_t level = _cylinderFade[std::clamp(star.Y, 0, height - 1)];
				star.X = (std::int32_t)(random(0x3FFF) % (std::uint32_t)width);
				// (JJ2+ scales the speed by a setting of its own that is not known: 1.0 here)
				star.SpeedX = (std::int32_t)random(0x3F) * (level + 32);
				star.SpeedY = star.SpeedX / 4;
				star.Brightness = (std::int32_t)random(0xFF) * (64 - level) >> 6;
			}
		}

		// Each moves with the view at its speed, spread over 4 pixels by where it is between them, and adds white
		std::int64_t cameraX = (std::int64_t)std::floor((double)cullingRect.X * 65536.0);
		std::int64_t cameraY = (std::int64_t)std::floor((double)cullingRect.Y * 65536.0);
		for (auto& star : _warpStars) {
			std::int64_t moveX = star.SpeedX * cameraX, moveY = star.SpeedY * cameraY;
			std::int32_t fracX = (std::int32_t)((moveX >> 24) & 0xFF), fracY = (std::int32_t)((moveY >> 24) & 0xFF);
			std::int32_t px = star.X + (std::int32_t)(moveX >> 32), py = star.Y + (std::int32_t)(moveY >> 32);
			while (px < 0) { px += width; star.X += width; }
			while (px >= width) { px -= width; star.X -= width; }
			while (py < 0) { py += height; star.Y += height; }
			while (py >= height) { py -= height; star.Y -= height; }
			if (px == width - 1 || py == height - 1) {
				continue;
			}
			std::int32_t b = star.Brightness;
			std::int32_t weights[4] = {
				(256 - fracX) * b * (256 - fracY) >> 18, b * fracX * (256 - fracY) >> 18,
				(256 - fracX) * b * fracY >> 18, b * fracX * fracY >> 18
			};
			for (std::int32_t k = 0; k < 4; k++) {
				std::int32_t tx = px + (k & 1) - view.X, ty = py + (k >> 1) - view.Y;
				if (tx < 0 || ty < 0 || tx >= view.Width || ty >= view.Height) {
					continue;
				}
				std::uint32_t* pixel = &texels[ty * view.Width + tx];
				std::uint32_t c = *pixel, out = 0xFF000000u;
				for (std::int32_t ch = 0; ch < 24; ch += 8) {
					out |= std::min(((c >> ch) & 0xFF) + (std::uint32_t)weights[k] * 4, 255u) << ch;
				}
				*pixel = out;
			}
		}
	}

	void TileMap::SetMenuTextures(const std::uint8_t* texture16, const std::uint8_t* texture32, const std::uint8_t* texture128)
	{
		_menuTextures.assign(texture16, texture16 + 16 * 16);
		_menuTextures.insert(_menuTextures.end(), texture32, texture32 + 32 * 32);
		_menuTextures.insert(_menuTextures.end(), texture128, texture128 + 128 * 128);
	}

	void TileMap::DrawMenuLayer(RenderQueue& renderQueue, TileMapLayer& layer, const Rectf& cullingRect, const TextureView& view)
	{
		std::int32_t layerIndex = (std::int32_t)(&layer - _layers.data());
		std::int32_t width = view.Width, height = view.Height;
		if (ContentResolver::Get().IsHeadless() || width <= 0 || height <= 0 || _menuTextures.size() != 16 * 16 + 32 * 32 + 128 * 128) {
			return;
		}

		// As JJ2+ 6.6d in 16-bit color (plus.dll 0x101dbee0, rows 0x10202b40; the pictures 0x10225550, recolored by
		// 0x10225db0): JJ2's menu pictures moved into the palette rows the script chose (the 16x16 and 32x32 from 0xD0,
		// the 128x128 from 0xE0; the other way round with lightToDark), the holes of the 32x32 filled with the 16x16
		// turning backwards, those of the 128x128 with the 32x32 sliding, and that turned and zoomed about the pivot,
		// all by the frame (jjRenderFrame)
		const LayerTexture& t = layer.Texture;
		std::uint8_t texture16[16 * 16], texture32[32 * 32];
		std::unique_ptr<std::uint8_t[]> texture128 = std::make_unique<std::uint8_t[]>(128 * 128);
		auto recolor = [&t](const std::uint8_t* src, std::uint8_t* dst, std::int32_t count, std::uint8_t base, std::uint8_t row) {
			for (std::int32_t i = 0; i < count; i++) {
				std::uint8_t v = (std::uint8_t)(src[i] - base);
				dst[i] = (src[i] == 0 ? 0 : (std::uint8_t)((t.Option ? 15 - v : v) + row));
			}
		};
		recolor(&_menuTextures[0], texture16, 16 * 16, 0xD0, t.Red);
		recolor(&_menuTextures[16 * 16], texture32, 32 * 32, 0xD0, t.Green);
		recolor(&_menuTextures[16 * 16 + 32 * 32], texture128.get(), 128 * 128, 0xE0, t.Blue);

		std::int32_t time = t.Ticks;
		std::uint8_t detail[32 * 32];
		{
			std::int32_t zoom = (Sin1024(time + 0x100) >> 4) + 0x3000;
			std::int32_t s = Sin1024(-2 * time) * 16384 / zoom;
			std::int32_t c = Sin1024(-2 * time + 0x100) * 16384 / zoom;
			std::uint32_t v = (std::uint32_t)((c - s) * 8);
			std::uint32_t u = (std::uint32_t)(-(c + s) * 8);
			for (std::int32_t y = 0, i = 0; y < 32; y++) {
				for (std::int32_t x = 0; x < 32; x++, i++) {
					std::uint8_t p = texture32[i];
					if (p == 0) {
						p = texture16[((((std::uint32_t)((std::int32_t)v >> 4) & 0xF000u) | u) >> 12) & 0xFF];
					}
					detail[i] = p;
					v += (std::uint32_t)s;
					u += (std::uint32_t)c;
				}
				v -= (std::uint32_t)(c + s * 32);
				u += (std::uint32_t)(s - c * 32);
			}
		}
		std::unique_ptr<std::uint8_t[]> picture = std::make_unique<std::uint8_t[]>(128 * 128);
		{
			std::uint32_t u = (std::uint32_t)(Sin1024(-2 * time) >> 10);
			std::uint32_t v = (std::uint32_t)(Sin1024(time + 0x100) >> 5);
			for (std::int32_t y = 0, i = 0; y < 128; y++) {
				for (std::int32_t x = 0; x < 128; x++, i++, u++) {
					std::uint8_t p = texture128[i];
					picture[i] = (p != 0 ? p : detail[(v & 0x3E0) + (u & 0x1F)]);
				}
				v += 0x20;
			}
		}

		// (on the inner surfaces it turns and zooms at the inner auto speeds, 1.0 being the rate of the others)
		std::uint32_t turnRate = 0x10000, zoomRate = 0x10000;
		if (t.Surface >= 3) {
			turnRate = (std::uint32_t)(std::int32_t)(t.InnerAutoSpeedX * 65536.0f);
			zoomRate = (std::uint32_t)(std::int32_t)(t.InnerAutoSpeedY * 65536.0f);
		}
		std::int32_t angle = (std::int32_t)((std::uint32_t)time * turnRate) >> 17;
		std::int32_t zoom = (Sin1024((std::int32_t)((std::uint32_t)time * zoomRate) >> 16) >> 5) + 0x3000;
		std::int32_t stepX = Sin1024(angle + 0x100) * 16384 / zoom;
		std::int32_t stepY = Sin1024(angle + 0x200) * 16384 / zoom;
		// (the pivot is in the whole of the view the part drawn is of)
		float pivotX = (float)view.VirtualWidth * t.ParamX - (float)view.OffsetX;
		float pivotY = (float)view.VirtualHeight * t.ParamY - (float)view.OffsetY;
		std::int32_t firstU = (std::int32_t)((float)stepY * pivotY - (float)stepX * pivotX);
		std::int32_t firstV = (std::int32_t)(-((float)stepY * pivotX + (float)stepX * pivotY));
		auto palette = ContentResolver::Get().GetPalettes();
		std::unique_ptr<std::uint32_t[]> texels = std::make_unique<std::uint32_t[]>(width * height);
		for (std::int32_t row = 0; row < height; row++) {
			std::uint32_t u = (std::uint32_t)firstU - (std::uint32_t)stepY * (std::uint32_t)row;
			std::uint32_t v = (std::uint32_t)stepX * (std::uint32_t)row + (std::uint32_t)firstV;
			std::uint32_t* out = &texels[row * width];
			for (std::int32_t col = 0; col < width; col++) {
				// (the 128x128 picture is 256x256 to JJ2+: four of it)
				out[col] = palette[picture[((v >> 16) & 0x7F) * 128 + ((u >> 16) & 0x7F)]] | 0xFF000000u;
				u += (std::uint32_t)stepX;
				v += (std::uint32_t)stepY;
			}
		}

		Texture* target = GetScreenTexture(layerIndex, width, height);
		target->LoadFromTexels((std::uint8_t*)texels.get(), 0, 0, width, height);

		auto* command = RentRenderCommand(LayerRendererType::Default);
		auto* instanceBlock = command->GetInstanceBlock();
		instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(1.0f, 0.0f, 1.0f, 0.0f);
		instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue((float)width, (float)height);
		instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf::White.Data());
		command->SetTransformation(Matrix4x4f::Translation(cullingRect.X + (float)view.X, cullingRect.Y + (float)view.Y, 0.0f));
		command->SetLayer(layer.Description.Depth);
		command->GetMaterial().SetTexture(*target);
		renderQueue.AddCommand(command);
	}

	void TileMap::DrawTileMenuLayer(RenderQueue& renderQueue, TileMapLayer& layer, const Rectf& cullingRect, const TextureView& view)
	{
		constexpr std::int32_t Size = 256;
		std::int32_t layerIndex = (std::int32_t)(&layer - _layers.data());
		std::int32_t width = view.Width, height = view.Height;
		if (ContentResolver::Get().IsHeadless() || width <= 0 || height <= 0) {
			return;
		}

		// As JJ2+ 6.6d in 16-bit color (plus.dll 0x101dc850 with fullSize, 0x101dc3a0 without; rows 0x10201a00 and
		// 0x10201e50; the tiles 0x102288f0): MENU made of the layer's own tiles. Its tiles (0, 0) to (1, 1) as a 64x64
		// picture with the holes filled by its tile (0, 2) turning backwards, and the layer's picture with its holes
		// filled by that, sliding; then turned and zoomed about the pivot by the frame, at half size unless fullSize.
		// (JJ2+ takes the small pictures from the tiles even when the layer has a picture of its own; here they are
		// the same parts of the layer's picture)
		const LayerTexture& t = layer.Texture;
		std::unique_ptr<std::uint8_t[]> src = std::make_unique<std::uint8_t[]>(Size * Size);
		GetLayerPicture(layerIndex, src.get());

		std::int32_t time = t.Ticks;
		std::uint8_t detail[64 * 64];
		{
			std::int32_t zoom = (Sin1024(time + 0x100) >> 4) + 0x3000;
			std::int32_t s = Sin1024(-2 * time) * 16384 / zoom;
			std::int32_t c = Sin1024(-2 * time + 0x100) * 16384 / zoom;
			std::uint32_t v = (std::uint32_t)((c - s) * 16);
			std::uint32_t u = (std::uint32_t)(-(c + s) * 16);
			for (std::int32_t y = 0, i = 0; y < 64; y++) {
				for (std::int32_t x = 0; x < 64; x++, i++) {
					std::uint8_t p = src[y * Size + x];
					if (p == 0) {
						std::uint32_t k = ((((std::uint32_t)((std::int32_t)v >> 4) & 0x1F000u) | u) >> 12) & 0x3FF;
						p = src[(64 + (k >> 5)) * Size + (k & 31)];
					}
					detail[i] = p;
					v += (std::uint32_t)s;
					u += (std::uint32_t)c;
				}
				v -= (std::uint32_t)(c + s * 64);
				u += (std::uint32_t)(s - c * 64);
			}
		}
		std::unique_ptr<std::uint8_t[]> picture = std::make_unique<std::uint8_t[]>(Size * Size);
		{
			std::uint32_t u = (std::uint32_t)(Sin1024(-2 * time) >> 9);
			std::uint32_t v = (std::uint32_t)(Sin1024(time + 0x100) >> 4);
			for (std::int32_t y = 0, i = 0; y < Size; y++) {
				for (std::int32_t x = 0; x < Size; x++, i++, u++) {
					std::uint8_t p = src[i];
					picture[i] = (p != 0 ? p : detail[(v & 0xFC0) + (u & 0x3F)]);
				}
				v += 0x40;
			}
		}

		// (on the inner surfaces it turns and zooms at the inner auto speeds, 1.0 being the rate of the others)
		std::uint32_t turnRate = 0x10000, zoomRate = 0x10000;
		if (t.Surface >= 3) {
			turnRate = (std::uint32_t)(std::int32_t)(t.InnerAutoSpeedX * 65536.0f);
			zoomRate = (std::uint32_t)(std::int32_t)(t.InnerAutoSpeedY * 65536.0f);
		}
		std::int32_t angle = (std::int32_t)((std::uint32_t)time * turnRate) >> 17;
		std::int32_t zoom = (Sin1024((std::int32_t)((std::uint32_t)time * zoomRate) >> 16) >> 5) + 0x3000;
		std::int32_t stepX = Sin1024(angle + 0x100) * 16384 / zoom;
		std::int32_t stepY = Sin1024(angle + 0x200) * 16384 / zoom;
		// (the pivot is in the whole of the view the part drawn is of)
		float pivotX = (float)view.VirtualWidth * t.ParamX - (float)view.OffsetX;
		float pivotY = (float)view.VirtualHeight * t.ParamY - (float)view.OffsetY;
		std::int32_t firstU = (std::int32_t)((float)stepY * pivotY - (float)stepX * pivotX);
		std::int32_t firstV = (std::int32_t)(-((float)stepY * pivotX + (float)stepX * pivotY));
		std::int32_t shift = (t.Option ? 16 : 15);
		auto palette = ContentResolver::Get().GetPalettes();
		std::unique_ptr<std::uint32_t[]> texels = std::make_unique<std::uint32_t[]>(width * height);
		for (std::int32_t row = 0; row < height; row++) {
			std::uint32_t u = (std::uint32_t)firstU - (std::uint32_t)stepY * (std::uint32_t)row;
			std::uint32_t v = (std::uint32_t)stepX * (std::uint32_t)row + (std::uint32_t)firstV;
			std::uint32_t* out = &texels[row * width];
			for (std::int32_t col = 0; col < width; col++) {
				out[col] = palette[picture[((v >> shift) & 0xFF) * Size + ((u >> shift) & 0xFF)]] | 0xFF000000u;
				u += (std::uint32_t)stepX;
				v += (std::uint32_t)stepY;
			}
		}

		Texture* target = GetScreenTexture(layerIndex, width, height);
		target->LoadFromTexels((std::uint8_t*)texels.get(), 0, 0, width, height);

		auto* command = RentRenderCommand(LayerRendererType::Default);
		auto* instanceBlock = command->GetInstanceBlock();
		instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(1.0f, 0.0f, 1.0f, 0.0f);
		instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue((float)width, (float)height);
		instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf::White.Data());
		command->SetTransformation(Matrix4x4f::Translation(cullingRect.X + (float)view.X, cullingRect.Y + (float)view.Y, 0.0f));
		command->SetLayer(layer.Description.Depth);
		command->GetMaterial().SetTexture(*target);
		renderQueue.AddCommand(command);
	}

	void TileMap::DrawTunnelLayer(RenderQueue& renderQueue, TileMapLayer& layer, const Rectf& cullingRect, const TextureView& view, float x, float y)
	{
		constexpr std::int32_t Size = 256;
		std::int32_t layerIndex = (std::int32_t)(&layer - _layers.data());
		// (the table is the size of the whole of the view the part drawn is of: the layer's on an inner layer)
		std::int32_t width = view.VirtualWidth, height = view.VirtualHeight;
		if (ContentResolver::Get().IsHeadless() || width <= 0 || height <= 0 || view.Width <= 0 || view.Height <= 0) {
			return;
		}

		// As JJ2+ 6.6d in 16-bit color (plus.dll 0x10226190, rows 0x10203db0)
		const LayerTexture& t = layer.Texture;
		std::unique_ptr<std::uint8_t[]> src = std::make_unique<std::uint8_t[]>(Size * Size);
		GetLayerPicture(layerIndex, src.get());

		// The table (0x10228de0), twice the view each way with its middle at (width, height): for each pixel the angle
		// (a turn is 65536) and how far in it is (1024 - log2 of the distance squared, times 32, in 1/1024), the lowest
		// 6 bits of that given to the fade level, which darkens the middle. (A view too large for a table, as a large
		// inner layer, has each pixel worked out as it is drawn: the same values)
		auto point = [height](std::int32_t px, std::int32_t py, std::int32_t& angle, std::int32_t& depthLevel) {
			if (py == 0) {
				angle = (px < 0 ? 0xC000 : 0x4000);
			} else {
				angle = (std::int32_t)(std::atan2((double)px, (double)py) / 6.283185307179586 * 65536.0);
			}
			std::int64_t d2 = (std::int64_t)px * px + (std::int64_t)py * py;
			double distance = (d2 != 0 ? (double)d2 : 1.0);
			std::uint32_t darkness = (std::uint32_t)(std::int64_t)(4194304.0 / distance * (double)(height * 2)) >> 13;
			std::int32_t depth = (std::int32_t)((1024.0 - std::log2(distance) * 32.0) * 1024.0);
			depthLevel = (depth & ~63) | (63 - (std::int32_t)std::min(darkness, 63u));
		};
		constexpr std::int64_t MaxTablePixels = 4096 * 4096;
		bool useTable = ((std::int64_t)width * height * 4 <= MaxTablePixels);
		if (useTable && (_tunnel.Width != width || _tunnel.Height != height)) {
			_tunnel.Width = width;
			_tunnel.Height = height;
			_tunnel.Angle.resize((std::size_t)width * height * 4);
			_tunnel.Depth.resize((std::size_t)width * height * 4);
			std::size_t i = 0;
			for (std::int32_t py = height; py > -height; py--) {
				for (std::int32_t px = -width; px < width; px++, i++) {
					point(px, py, _tunnel.Angle[i], _tunnel.Depth[i]);
				}
			}
		}

		std::unique_ptr<std::uint32_t[]> colors = std::make_unique<std::uint32_t[]>(64 * 128);
		BuildFadeColors(t, colors.get());

		// Its middle is at the fade position (from 0 to 1 of the view); the layer's position turns it (4 pixels a texel)
		// and moves it in (a pixel a texel). The part drawn is looked up from where it is in the view
		double fadeX = std::clamp(t.ParamX, 0.0f, 1.0f), fadeY = std::clamp(t.ParamY, 0.0f, 1.0f);
		std::int32_t firstX = -(std::int32_t)((fadeX - 1.0) * (double)width) + view.OffsetX;
		std::int32_t firstY = -(std::int32_t)((fadeY - 1.0) * (double)height) + view.OffsetY;
		std::int32_t turn = (std::int32_t)(std::int64_t)std::floor(x * 65536.0f) >> 10;
		std::int32_t move = (std::int32_t)(std::int64_t)std::floor(y * 65536.0f) >> 8;
		bool spiral = t.Option, fade = (t.Fade != 0);
		std::unique_ptr<std::uint32_t[]> texels = std::make_unique<std::uint32_t[]>(view.Width * view.Height);
		for (std::int32_t row = 0; row < view.Height; row++) {
			// (the fade position keeps it within the table)
			std::int32_t tableRow = std::clamp(firstY + row, 0, height * 2 - 1);
			std::size_t i = (std::size_t)tableRow * (width * 2);
			std::uint32_t* out = &texels[row * view.Width];
			for (std::int32_t col = 0; col < view.Width; col++) {
				std::int32_t k = std::clamp(firstX + col, 0, width * 2 - 1);
				std::int32_t angle, depthLevel;
				if (useTable) {
					angle = _tunnel.Angle[i + k];
					depthLevel = _tunnel.Depth[i + k];
				} else {
					point(k - width, height - tableRow, angle, depthLevel);
				}
				std::uint32_t depth = (std::uint32_t)depthLevel;
				std::uint32_t u = (std::uint32_t)angle + (std::uint32_t)turn;
				if (spiral) {
					// The spiral turns it the more the further in (the depth squared)
					std::uint64_t d = depth & ~63u;
					u += (std::uint32_t)((d * d) >> 24);
				}
				std::uint32_t texel = src[((depth + (std::uint32_t)move) & 0xFF00) | (((std::int32_t)u >> 8) & 0xFF)];
				std::int32_t level = (fade ? (std::int32_t)(depth & 63) : 63);
				// (the colors of the picture are taken from the upper half of the palette)
				out[col] = colors[level * 128 + (texel & 0x7F)];
			}
		}

		Texture* target = GetScreenTexture(layerIndex, view.Width, view.Height);
		target->LoadFromTexels((std::uint8_t*)texels.get(), 0, 0, view.Width, view.Height);

		auto* command = RentRenderCommand(LayerRendererType::Default);
		auto* instanceBlock = command->GetInstanceBlock();
		instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(1.0f, 0.0f, 1.0f, 0.0f);
		instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue((float)view.Width, (float)view.Height);
		instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf::White.Data());
		command->SetTransformation(Matrix4x4f::Translation(cullingRect.X + (float)view.X, cullingRect.Y + (float)view.Y, 0.0f));
		command->SetLayer(layer.Description.Depth);
		command->GetMaterial().SetTexture(*target);
		renderQueue.AddCommand(command);
	}

	std::int32_t TileMap::Sin1024(std::int32_t angle)
	{
		// JJ2's sine table: 1024 steps a turn, 1.0 = 65536
		// (as jjSin() in the scripts)
		return (std::int32_t)(std::sin((angle & 1023) * 6.283185307179586 / 1024.0) * 65536.0);
	}

	void TileMap::GetTilePicture(std::int32_t tileId, std::uint8_t* pixels)
	{
		constexpr std::int32_t Size = TileSet::DefaultTileSize;
		if (auto it = _tilePictures.find(tileId); it != _tilePictures.end()) {
			std::memcpy(pixels, it->second.data(), Size * Size);
			return;
		}
		std::memset(pixels, 0, Size * Size);
		if (tileId < 0) {
			return;
		}
		for (auto& part : _tileSets) {
			if (tileId >= part.Count) {
				tileId -= part.Count;
				continue;
			}
			if (part.Data == nullptr) {
				return;
			}
			tileId += part.Offset;
			if (part.SheetWidth == 0) {
				part.SheetWidth = -1;
				ContentResolver::Get().ReadTileSetSheet(part.Data->FilePath, part.Remapping.empty() ? nullptr : part.Remapping.data(), part.Sheet, part.SheetWidth);
			}
			if (part.SheetWidth < Size) {
				return;
			}
			std::int32_t perRow = part.SheetWidth / Size;
			std::size_t x = (tileId % perRow) * Size, y = (tileId / perRow) * Size;
			for (std::int32_t row = 0; row < Size; row++) {
				std::size_t from = (y + row) * part.SheetWidth + x;
				if (from + Size <= part.Sheet.size()) {
					std::memcpy(&pixels[row * Size], &part.Sheet[from], Size);
				}
			}
			return;
		}
	}

	void TileMap::GetTileMaskPixels(std::int32_t tileId, std::uint8_t* mask)
	{
		constexpr std::int32_t Size = TileSet::DefaultTileSize;
		std::memset(mask, 0, Size * Size);
		if (tileId < 0) {
			return;
		}
		TileSet* tileSet = ResolveTileSet(tileId);
		const std::uint8_t* packed = (tileSet != nullptr ? tileSet->GetTileMask(tileId) : nullptr);
		if (packed != nullptr) {
			for (std::int32_t i = 0; i < Size * Size; i++) {
				mask[i] = (packed[i >> 3] >> (i & 7)) & 1;
			}
		}
	}

	bool TileMap::IsExtraTileSet(std::int32_t index, StringView tileSetPath, std::int32_t offset, std::int32_t count) const
	{
		if (index + 1 >= (std::int32_t)_tileSets.size()) {
			return false;
		}
		const auto& part = _tileSets[index + 1];
		return (part.Data != nullptr && part.Offset == offset && part.Count == count && Death::Containers::StringUtils::lowercase(part.Data->FilePath) == tileSetPath);
	}

	bool TileMap::AddTileSetAtRuntime(StringView tileSetPath, std::int32_t offset, std::int32_t& count, const std::uint8_t* paletteRemapping)
	{
		AddTileSet(tileSetPath, (std::uint16_t)offset, 0, paletteRemapping);
		auto& part = _tileSets.back();
		if (part.Data == nullptr || offset < 0 || offset >= part.Data->TileCount) {
			_tileSets.pop_back();
			return false;
		}
		count = std::clamp(count, 0, part.Data->TileCount - offset);
		if (GetTotalTileCount() + count > 0x1000) {
			_tileSets.pop_back();
			return false;
		}
		part.Count = count;

		constexpr std::int32_t NewOffset = 0x4000;
		std::int32_t oldOffset = (std::int32_t)_animatedTilesOffset;
		if (GetTotalTileCount() > oldOffset) {
			auto move = [oldOffset](LayerTile& tile) {
				if (tile.TileID >= oldOffset) {
					tile.TileID = (decltype(tile.TileID))(tile.TileID - oldOffset + NewOffset);
				}
				if (tile.DestructAnimation >= oldOffset) {
					tile.DestructAnimation = (decltype(tile.DestructAnimation))(tile.DestructAnimation - oldOffset + NewOffset);
				}
			};
			for (auto& layer : _layers) {
				for (std::int32_t i = 0; i < layer.LayoutSize.X * layer.LayoutSize.Y; i++) {
					move(layer.Layout[i]);
				}
			}
			for (auto& saved : _sprLayerForRollback) {
				move(saved.Tile);
			}
			_animatedTilesOffset = NewOffset;
		}
		return true;
	}

	std::int32_t TileMap::GetAnimatedTileFrame(std::int32_t index) const
	{
		if (index < 0 || index >= (std::int32_t)_animatedTiles.size()) {
			return 0;
		}
		const auto& anim = _animatedTiles[index];
		return anim.Tiles[anim.CurrentTileIdx].TileID;
	}

	bool TileMap::IsTileSetIndexed(std::int32_t tileId)
	{
		TileSet* tileSet = ResolveTileSet(tileId);
		return (tileSet != nullptr && tileSet->IsIndexed);
	}

	/** @brief Overrides the collision mask of the specified tile */
	bool TileMap::OverrideTileMask(std::int32_t tileId, StaticArrayView<TileSet::DefaultTileSize * TileSet::DefaultTileSize, std::uint8_t> tileMask)
	{
		TileSet* tileSet = ResolveTileSet(tileId);
		if (tileSet == nullptr) {
			return false;
		}

		// Remembered so PruneTilesetAtlas() knows this atlas carries patched-in masks it must not rebuild away
		_tilesOverridden = true;
		return tileSet->OverrideTileMask(tileId, tileMask);
	}

	void TileMap::SetTileDestructibleEventParams(LayerTile& tile, TileDestructType type, std::uint16_t tileParams)
	{
		tile.DestructType = type;
		tile.DestructAnimation = std::int16_t(tile.TileID);
		if (tile.TileID >= _animatedTilesOffset) {
			tile.TileID = _animatedTiles[tile.DestructAnimation - _animatedTilesOffset].Tiles[0].TileID;
		}
		tile.TileParams = tileParams;
		tile.DestructFrameIndex = 0;
	}

	std::int32_t TileMap::GetTileDestructibleFrameCount(const LayerTile& tile)
	{
		if (tile.DestructAnimation >= _animatedTilesOffset) {
			return (std::int32_t)_animatedTiles[tile.DestructAnimation - _animatedTilesOffset].Tiles.size() - 2;
		}
		return 1;
	}

	Array<StringView> TileMap::GetUsedTileSetPaths() const
	{
		Array<StringView> result;
		arrayReserve(result, _tileSets.size());

		for (const auto& tileSetPart : _tileSets) {
			if (tileSetPart.Data != nullptr && !tileSetPart.Data->FilePath.empty()) {
				arrayAppend(result, tileSetPart.Data->FilePath);
			}
		}

		return result;
	}

	std::int32_t TileMap::GetParticleDebrisStep(std::int32_t debrisSize, std::int32_t frameWidth, std::int32_t frameHeight)
	{
		std::int32_t step = debrisSize + 1;
		if (MaxParticleDebrisPerBurst > 0) {
			// Walk the frame in coarser steps until the burst fits the budget. The producers derive the particle
			// size from the step, so the sprite is still covered edge to edge - by fewer, bigger particles, which
			// for an exploding sprite is nearly indistinguishable in motion. The upper bound keeps the loop
			// finite for a degenerate frame; the biggest sprite in the game needs 9.
			while (step < 64 && ((frameWidth + step - 1) / step) * ((frameHeight + step - 1) / step) > MaxParticleDebrisPerBurst) {
				step++;
			}
		}
		return step;
	}

	void TileMap::CreateDebris(const DestructibleDebris& debris)
	{
		// The user can switch the effect off altogether (see ParticleQuality); the reduced quality is applied by
		// the producers, which know what half of their burst is - a single particle handed in here is left alone
		if (PreferencesCache::Particles == ParticleQuality::Off) {
			return;
		}

		// Every live particle pins a pooled render command and a slice of the streaming uniform buffers, so on the
		// consoles the effect has a budget (see MaxDebrisCount) and new particles are dropped once it is used up
		if (MaxDebrisCount > 0 && (std::int32_t)_debrisList.size() >= MaxDebrisCount) {
			return;
		}

		auto& spriteLayer = _layers[_sprLayerIndex];
		if ((debris.Flags & DebrisFlags::Disappear) == DebrisFlags::Disappear && debris.Depth <= spriteLayer.Description.Depth) {
			std::int32_t x = (std::int32_t)debris.Pos.X / TileSet::DefaultTileSize;
			std::int32_t y = (std::int32_t)debris.Pos.Y / TileSet::DefaultTileSize;
			if (x < 0 || y < 0 || x >= spriteLayer.LayoutSize.X || y >= spriteLayer.LayoutSize.Y) {
				return;
			}

			std::int32_t tileId = ResolveTileID(spriteLayer.Layout[x + y * spriteLayer.LayoutSize.X]);
			TileSet* tileSet = ResolveTileSet(tileId);
			if (tileSet != nullptr) {
				if (tileSet->IsTileFilled(tileId)) {
					return;
				}

				if (_sprLayerIndex + 1 < _layers.size() && _layers[_sprLayerIndex + 1].Description.SpeedX == 1.0f && _layers[_sprLayerIndex + 1].Description.SpeedY == 1.0f) {
					tileId = ResolveTileID(_layers[_sprLayerIndex + 1].Layout[x + y * spriteLayer.LayoutSize.X]);
					if (tileSet->IsTileFilled(tileId)) {
						return;
					}
				}
			}
		}

		_debrisList.push_back(debris);
	}

	void TileMap::CreateTileDebris(std::int32_t tileId, std::int32_t x, std::int32_t y)
	{
		static const float SpeedMultiplier[] = { -2, 2, -1, 1 };
		constexpr std::int32_t QuarterSize = TileSet::DefaultTileSize / 2;

		// Tile #0 is always empty
		if (tileId == 0 || PreferencesCache::Particles == ParticleQuality::Off) {
			return;
		}

		// A tile always breaks into its four quarters, so it is dropped as a whole once the budget is used up
		if (MaxDebrisCount > 0 && (std::int32_t)_debrisList.size() + 4 > MaxDebrisCount) {
			return;
		}

		TileSet* tileSet = ResolveTileSet(tileId);
		if (tileSet == nullptr) {
			return;
		}
		// Rebase into the containing texture chunk (a no-op single-texture lookup normally)
		Texture* tileTexture = tileSet->ResolveTextureDiffuse(tileId);
		if (tileTexture == nullptr) {
			return;
		}

		std::uint16_t z = _layers[_sprLayerIndex].Description.Depth + 80;

		Vector2i texSize = tileTexture->GetSize();
		float texScaleX = float(QuarterSize) / float(texSize.X);
		float texBiasX = ((tileId % tileSet->TilesPerRow) * (TileSet::DefaultTileSize + 2.0f) + 1.0f) / float(texSize.X);
		float texScaleY = float(QuarterSize) / float(texSize.Y);
		float texBiasY = ((tileId / tileSet->TilesPerRow) * (TileSet::DefaultTileSize + 2.0f) + 1.0f) / float(texSize.Y);

		// TODO: Implement flip here
		/*if (isFlippedX) {
			texBiasX += texScaleX;
			texScaleX *= -1;
		}
		if (isFlippedY) {
			texBiasY += texScaleY;
			texScaleY *= -1;
		}*/

		for (std::int32_t i = 0; i < 4; i++) {
			DestructibleDebris& debris = _debrisList.emplace_back();
			debris.Pos = Vector2f(x * TileSet::DefaultTileSize + (i % 2) * QuarterSize, y * TileSet::DefaultTileSize + (i / 2) * QuarterSize);
			debris.Depth = z;
			debris.Size = Vector2f(QuarterSize, QuarterSize);
			debris.Speed = Vector2f(SpeedMultiplier[i] * Random().FastFloat(0.8f, 1.2f), -4.0f * Random().FastFloat(0.8f, 1.2f));
			debris.Acceleration = Vector2f(0.0f, 0.3f);

			debris.Scale = 1.0f;
			debris.ScaleSpeed = Random().FastFloat(-0.01f, -0.002f);
			debris.Angle = 0.0f;
			debris.AngleSpeed = SpeedMultiplier[i] * Random().FastFloat(0.0f, 0.014f);

			debris.Alpha = 1.0f;
			debris.AlphaSpeed = -0.01f;

			debris.Time = 120.0f;

			debris.TexScaleX = texScaleX;
			debris.TexBiasX = texBiasX + ((i % 2) * QuarterSize / float(texSize.X));
			debris.TexScaleY = texScaleY;
			debris.TexBiasY = texBiasY + ((i / 2) * QuarterSize / float(texSize.Y));

			debris.DiffuseTexture = tileTexture;
			// The tileset atlas is indexed now, so recolor tile debris through palette row 0 (or -1 if baked)
			debris.PaletteOffset = (tileSet->IsIndexed ? 0 : -1);
			debris.Flags = DebrisFlags::None;
		}
	}

	void TileMap::CreateParticleDebris(const GraphicResource* res, Vector3f pos, Vector2f force, std::int32_t currentFrame, bool isFacingLeft)
	{
		constexpr std::int32_t DebrisSize = 3;

		if (res->Base->TextureDiffuse == nullptr || PreferencesCache::Particles == ParticleQuality::Off) {
			return;
		}

		float x = pos.X - res->Base->Hotspot.X;
		float y = pos.Y - res->Base->Hotspot.Y;
		Vector2i texSize = res->Base->TextureDiffuse->GetSize();
		// Walk the frame's own area - anything outside it belongs to another frame in the sheet - and
		// spawn the particles where the trimmed frame is drawn, shifted by its offset inside the cell
		const Recti debrisRect = res->Base->GetFrameRect(currentFrame);
		const Vector2i frameOffset = res->Base->GetFrameOffset(currentFrame);

		// A big sprite would emit over a thousand particles at the plain step, which the consoles cannot afford
		const std::int32_t step = GetParticleDebrisStep(DebrisSize, debrisRect.W, debrisRect.H);
		const float particleSize = (float)(step - 1);
		// The low quality leaves out every other cell of the walk (a checkerboard), which halves the burst while
		// still covering the whole sprite - the particles keep their size, the cloud just comes out thinner
		const bool halved = (PreferencesCache::Particles == ParticleQuality::Low);

		for (std::int32_t fy = 0; fy < debrisRect.H; fy += step) {
			if (MaxDebrisCount > 0 && (std::int32_t)_debrisList.size() >= MaxDebrisCount) {
				break;
			}
			for (std::int32_t fx = 0; fx < debrisRect.W; fx += step) {
				if (halved && (((fx + fy) / step) & 1) != 0) {
					continue;
				}

				float currentSize = particleSize * Random().FastFloat(0.2f, 1.1f);

				DestructibleDebris& debris = _debrisList.emplace_back();
				debris.Pos = Vector2f(x + (isFacingLeft ? res->Base->FrameDimensions.X - frameOffset.X - fx : frameOffset.X + fx), y + frameOffset.Y + fy);
				debris.Depth = (std::uint16_t)pos.Z;
				debris.Size = Vector2f(currentSize, currentSize);
				debris.Speed = Vector2f(force.X + ((fx - debrisRect.W / 2) + Random().FastFloat(-2.0f, 2.0f)) * (isFacingLeft ? -1.0f : 1.0f) * Random().FastFloat(2.0f, 8.0f) / debrisRect.W,
						force.Y - 1.0f * Random().FastFloat(2.2f, 4.0f));
				debris.Acceleration = Vector2f(0.0f, 0.2f);

				debris.Scale = 1.0f;
				debris.ScaleSpeed = 0.0f;
				debris.Angle = 0.0f;
				debris.AngleSpeed = 0.0f;

				debris.Alpha = 1.0f;
				debris.AlphaSpeed = -0.002f;

				debris.Time = 320.0f;

				debris.TexScaleX = (currentSize / float(texSize.X));
				debris.TexBiasX = ((float(debrisRect.X) + (float)fx) / float(texSize.X));
				debris.TexScaleY = (currentSize / float(texSize.Y));
				debris.TexBiasY = ((float(debrisRect.Y) + (float)fy) / float(texSize.Y));

				debris.DiffuseTexture = res->Base->TextureDiffuse.get();
				// Indexed sprite debris is recolored at draw time; -1 keeps a baked (e.g., tileset) texture on plain Sprite
				debris.PaletteOffset = (((res->Base->Flags & GenericGraphicResourceFlags::Indexed) == GenericGraphicResourceFlags::Indexed) ? (std::int32_t)res->PaletteOffset : -1);
				debris.Flags = DebrisFlags::Bounce;
			}
		}
	}

	void TileMap::CreateSpriteDebris(const GraphicResource* res, Vector3f pos, std::int32_t count)
	{
		if (res->Base->TextureDiffuse == nullptr || PreferencesCache::Particles == ParticleQuality::Off) {
			return;
		}

		float x = pos.X - res->Base->Hotspot.X;
		float y = pos.Y - res->Base->Hotspot.Y;
		Vector2i texSize = res->Base->TextureDiffuse->GetSize();

		if (PreferencesCache::Particles == ParticleQuality::Low) {
			// Half the burst, but never none of it (the speed below scales with the count, so the survivors
			// also fly a little slower - a smaller burst reads as one either way)
			count = (count + 1) / 2;
		}

		if (MaxDebrisCount > 0) {
			// Clamped instead of dropped: the count is the caller's intent (and also scales the speed below),
			// so a partial burst still reads as the same effect
			count = std::min(count, MaxDebrisCount - (std::int32_t)_debrisList.size());
		}

		for (std::int32_t i = 0; i < count; i++) {
			float speedX = Random().FastFloat(-1.0f, 1.0f) * Random().FastFloat(0.2f, 0.8f) * count;

			std::int32_t curAnimFrame = res->FrameOffset + Random().Next(0, res->FrameCount);
			Recti frameRect = res->Base->GetFrameRect(curAnimFrame);
			Vector2i frameOffset = res->Base->GetFrameOffset(curAnimFrame);

			DestructibleDebris& debris = _debrisList.emplace_back();
			debris.Pos = Vector2f(x, y);
			debris.Depth = (std::uint16_t)pos.Z;
			// Sized by the frame's own area rather than the logical cell: with trimmed frames the two
			// differ per frame, and stretching a trimmed frame over the whole cell visibly distorts it
			debris.Size = Vector2f((float)frameRect.W, (float)frameRect.H);
			debris.FrameOffset = Vector2f(frameOffset.X + (frameRect.W - res->Base->FrameDimensions.X) * 0.5f,
				frameOffset.Y + (frameRect.H - res->Base->FrameDimensions.Y) * 0.5f);
			debris.Speed = Vector2f(speedX, -1.0f * Random().FastFloat(2.2f, 4.0f));
			debris.Acceleration = Vector2f(0.0f, 0.2f);

			debris.Scale = 1.0f;
			debris.ScaleSpeed = -0.002f;
			debris.Angle = Random().FastFloat(0.0f, fTwoPi);
			debris.AngleSpeed = speedX * 0.02f;

			debris.Alpha = 1.0f;
			debris.AlphaSpeed = -0.002f;

			debris.Time = 560.0f;

			debris.TexScaleX = (float(frameRect.W) / float(texSize.X));
			debris.TexBiasX = (float(frameRect.X) / float(texSize.X));
			debris.TexScaleY = (float(frameRect.H) / float(texSize.Y));
			debris.TexBiasY = (float(frameRect.Y) / float(texSize.Y));

			debris.DiffuseTexture = res->Base->TextureDiffuse.get();
			// Indexed sprite debris is recolored at draw time; -1 keeps a baked texture on the plain Sprite shader
			debris.PaletteOffset = (((res->Base->Flags & GenericGraphicResourceFlags::Indexed) == GenericGraphicResourceFlags::Indexed) ? (std::int32_t)res->PaletteOffset : -1);
			debris.Flags = DebrisFlags::Bounce;
		}
	}

	void TileMap::UpdateDebris(float timeMult)
	{
		ZoneScopedC(0xA09359);

		std::int32_t size = (std::int32_t)_debrisList.size();
		for (std::int32_t i = 0; i < size; i++) {
			DestructibleDebris& debris = _debrisList[i];

			if (debris.Scale <= 0.0f || debris.Alpha <= 0.0f) {
				std::swap(debris, _debrisList[size - 1]);
				_debrisList.pop_back();
				i--;
				size--;
				continue;
			}

			debris.Time -= timeMult;
			if (debris.Time <= 0.0f) {
				// Time's up - fade out smoothly instead of popping while still partly visible (e.g., the Fire/Lightning
				// death effects, whose own AlphaSpeed is too slow to reach zero within their lifetime)
				debris.AlphaSpeed = std::min(debris.AlphaSpeed, -0.08f);
			}

			if ((debris.Flags & (DebrisFlags::Disappear | DebrisFlags::Bounce)) != DebrisFlags::None) {
				// Debris should collide with tilemap
				float nx = debris.Pos.X + debris.Speed.X * timeMult;
				float ny = debris.Pos.Y + debris.Speed.Y * timeMult;
				// Debris is a few pixels across and destroys nothing, so it samples the collision mask at
				// its centre rather than sweeping its whole box - a burst after an enemy dies is hundreds
				// of these, and the box test carries setup a point sample does not need
				if (IsTilePointEmpty((std::int32_t)nx, (std::int32_t)ny, true)) {
					// Nothing...
				} else if ((debris.Flags & DebrisFlags::Disappear) == DebrisFlags::Disappear) {
					debris.ScaleSpeed = -0.02f;
					debris.AlphaSpeed = -0.006f;
					debris.Speed = Vector2f::Zero;
					debris.Acceleration = Vector2f::Zero;
				} else {
					// Place us to the ground only if no horizontal movement was
					// involved (this prevents speeds resetting if the actor
					// collides with a wall from the side while in the air)
					if (IsTilePointEmpty((std::int32_t)nx, (std::int32_t)debris.Pos.Y, true)) {
						if (debris.Speed.Y > 0.0f) {
							debris.Speed.Y = -(debris.Elasticity * debris.Speed.Y);
							//OnHitFloorHook();
						} else {
							debris.Speed.Y = 0;
							//OnHitCeilingHook();
						}
					}

					// If the actor didn't move all the way horizontally,
					// it hit a wall (or was already touching it)
					if (IsTilePointEmpty((std::int32_t)debris.Pos.X, (std::int32_t)ny, true)) {
						debris.Speed.X = -(debris.Elasticity * debris.Speed.X);
						debris.AngleSpeed = -(debris.Elasticity * debris.AngleSpeed);
						//OnHitWallHook();
					}
				}
			}

			debris.Pos.X += debris.Speed.X * timeMult + 0.5f * debris.Acceleration.X * timeMult * timeMult;
			debris.Pos.Y += debris.Speed.Y * timeMult + 0.5f * debris.Acceleration.Y * timeMult * timeMult;

			if (debris.Acceleration.X != 0.0f) {
				debris.Speed.X = std::min(debris.Speed.X + debris.Acceleration.X * timeMult, 10.0f);
			}
			if (debris.Acceleration.Y != 0.0f) {
				debris.Speed.Y = std::min(debris.Speed.Y + debris.Acceleration.Y * timeMult, 10.0f);
			}

			debris.Scale += debris.ScaleSpeed * timeMult;
			debris.Angle += debris.AngleSpeed * timeMult;
			debris.Alpha += debris.AlphaSpeed * timeMult;
		}
	}

	std::int32_t TileMap::MapJJ2Layer(std::int32_t jj2Layer) const
	{
		if (_sprLayerIndex < 0 || jj2Layer < 1 || jj2Layer > 8) {
			return -1;
		}
		if (!_layerOrder.empty()) {
			return _jj2Layers[jj2Layer - 1];
		}
		if (jj2Layer == 4) {
			return _sprLayerIndex;
		}
		// Extended: the conversion leaves out unused layers, but a layer's depth still tells its number: 100 for each
		// layer from the sprite layer, or that compressed below -200 and above 300 (see JJ2Level)
		std::int32_t depth = (jj2Layer - 4) * 100;
		std::int32_t compressed = (depth < -200 ? -200 - (200 - depth) / 20 : (depth > 300 ? 300 + (depth - 300) / 20 : depth));
		for (std::int32_t i = 0; i < (std::int32_t)_layers.size(); i++) {
			std::int32_t layerDepth = ILevelHandler::MainPlaneZ - (std::int32_t)_layers[i].Description.Depth;
			if (i != _sprLayerIndex && (layerDepth == depth || layerDepth == compressed)) {
				return i;
			}
		}
		return -1;
	}

	// The depth of a layer `place` layers behind the sprite layer (JJ2Level gives the same)
	static std::uint16_t GetOrderedLayerDepth(std::int32_t place)
	{
		std::int32_t depth = place * 100;
		if (depth < -200) {
			depth = -200 - (200 - depth) / 20;
		} else if (depth > 300) {
			depth = 300 + (depth - 300) / 20;
		}
		return (std::uint16_t)std::clamp(ILevelHandler::MainPlaneZ - depth, 1, 2 * ILevelHandler::MainPlaneZ);
	}

	std::int32_t TileMap::AddScriptLayer(std::int32_t width, std::int32_t height)
	{
		_layers.emplace_back();
		ResetScriptLayer((std::int32_t)_layers.size() - 1, width, height);
		return (std::int32_t)_layers.size() - 1;
	}

	void TileMap::ResetScriptLayer(std::int32_t index, std::int32_t width, std::int32_t height)
	{
		TileMapLayer& layer = _layers[index];
		layer.LayoutSize = Vector2i(width, height);
		layer.Layout = std::make_unique<LayerTile[]>(width * height);
		for (std::int32_t i = 0; i < width * height; i++) {
			layer.Layout[i].DestructAnimation = -1;
			layer.Layout[i].Alpha = 255;
		}
		layer.Description = {};
		layer.Description.RendererType = LayerRendererType::Default;
		layer.Description.Color = Vector4f(1.0f, 1.0f, 1.0f, 1.0f);
		layer.Description.Depth = GetOrderedLayerDepth(4);
		layer.Visible = true;
		layer.Excluded = true;
		layer.HasTileMap = true;
	}

	void TileMap::CopyLayerTiles(std::int32_t from, std::int32_t to)
	{
		if (from < 0 || from == to || _layers[from].LayoutSize != _layers[to].LayoutSize) {
			return;
		}
		const TileMapLayer& source = _layers[from];
		TileMapLayer& target = _layers[to];
		for (std::int32_t i = 0; i < source.LayoutSize.X * source.LayoutSize.Y; i++) {
			// Only what is seen, the events of the sprite layer are not part of it
			target.Layout[i].TileID = source.Layout[i].TileID;
			target.Layout[i].Flags = (source.Layout[i].Flags & (LayerTileFlags::FlipX | LayerTileFlags::FlipY));
			target.Layout[i].Alpha = source.Layout[i].Alpha;
		}
		target.Description.RendererType = source.Description.RendererType;
		target.Description.Color = source.Description.Color;
	}

	void TileMap::PrepareScriptLayers(Compatibility::JJ2OriginalData* data)
	{
		if (!_layerOrder.empty() || _sprLayerIndex < 0) {
			return;
		}

		struct Entry { std::int32_t Order, Index; };
		SmallVector<Entry, 16> entries;
		std::int32_t numbers[8];
		auto addMissing = [&](const Compatibility::JJ2OriginalData::Layer* original) {
			std::int32_t index = AddScriptLayer(original != nullptr ? std::clamp(original->Width, 1, 1023) : 1, original != nullptr ? std::clamp(original->Height, 1, 1023) : 1);
			TileMapLayer& layer = _layers[index];
			layer.Visible = false;
			layer.HasTileMap = false;
			if (original != nullptr) {
				layer.Description.SpeedX = original->SpeedX;
				layer.Description.SpeedY = original->SpeedY;
				layer.Description.AutoSpeedX = original->AutoSpeedX;
				layer.Description.AutoSpeedY = original->AutoSpeedY;
				layer.Description.OffsetX = original->OffsetX;
				layer.Description.OffsetY = original->OffsetY;
				layer.Description.RepeatX = (original->Flags & 0x01) != 0;
				layer.Description.RepeatY = (original->Flags & 0x02) != 0;
				layer.Description.UseInherentOffset = (original->Flags & 0x04) != 0;
			}
			return index;
		};

		std::int32_t converted = (std::int32_t)_layers.size(), known = 0;
		if (data != nullptr) {
			for (const auto& original : data->Layers) {
				known += (original.Index >= 0 ? 1 : 0);
			}
		}
		if (data != nullptr && data->Layers.size() >= 8 && known == converted && data->Layers[3].Index == _sprLayerIndex) {
			for (std::size_t i = 0; i < data->Layers.size(); i++) {
				auto& original = data->Layers[i];
				if (original.Index < 0) {
					original.Index = addMissing(&original);
				}
				std::int32_t index = original.Index;
				entries.push_back({ original.Order, index });
				if (i < 8) {
					numbers[i] = index;
				}
			}
		} else {
			// Converted by an older version: only the depth of a layer tells its number
			bool known8 = (data != nullptr && data->Layers.size() >= 8);
			for (std::int32_t i = 0; i < 8; i++) {
				numbers[i] = MapJJ2Layer(i + 1);
			}
			for (std::int32_t i = 0; i < 8; i++) {
				if (numbers[i] < 0) {
					numbers[i] = addMissing(known8 ? &data->Layers[i] : nullptr);
					_layers[numbers[i]].Description.Depth = GetOrderedLayerDepth(i - 3);
				}
			}
			for (std::int32_t i = 0; i < (std::int32_t)_layers.size(); i++) {
				entries.push_back({ -(std::int32_t)_layers[i].Description.Depth, i });
			}
		}

		std::stable_sort(entries.begin(), entries.end(), [](const Entry& a, const Entry& b) {
			return a.Order < b.Order;
		});
		std::copy(std::begin(numbers), std::end(numbers), _jj2Layers);
		SmallVector<std::int32_t, 16> order;
		for (const auto& entry : entries) {
			order.push_back(entry.Index);
		}
		SetLayerOrder({ order.data(), order.size() });
	}

	void TileMap::SetLayerOrder(ArrayView<const std::int32_t> order)
	{
		std::int32_t sprite = 0;
		while (sprite < (std::int32_t)order.size() && order[sprite] != _sprLayerIndex) {
			sprite++;
		}
		for (auto& layer : _layers) {
			layer.Excluded = true;
		}
		// A layer that is there more than once is drawn at its first place
		_layerOrder.clear();
		for (std::int32_t i = 0; i < (std::int32_t)order.size(); i++) {
			TileMapLayer& layer = _layers[order[i]];
			if (layer.Excluded && order[i] != _sprLayerIndex) {
				layer.Description.Depth = GetOrderedLayerDepth(i - sprite);
			}
			layer.Excluded = false;
			_layerOrder.push_back(order[i]);
		}
	}

	std::uint16_t TileMap::GetScriptDrawDepth(std::int32_t jj2Layer) const
	{
		if (jj2Layer == 4) {
			return (std::uint16_t)ILevelHandler::SpritePlaneZ;
		}
		if (!_layerOrder.empty()) {
			// Counted from the sprite layer in the drawing order
			std::int32_t sprite = 0;
			while (_layerOrder[sprite] != _sprLayerIndex) {
				sprite++;
			}
			std::int32_t place = std::clamp(sprite + jj2Layer - 4, 0, (std::int32_t)_layerOrder.size() - 1);
			if (place != sprite) {
				return (std::uint16_t)(_layers[_layerOrder[place]].Description.Depth + 1);
			}
			return (std::uint16_t)(jj2Layer < 4 ? ILevelHandler::MainPlaneZ + 100 : ILevelHandler::MainPlaneZ - 100);
		}
		std::int32_t index = MapJJ2Layer(jj2Layer);
		if (index < 0) {
			return (std::uint16_t)(jj2Layer < 4 ? ILevelHandler::MainPlaneZ + 100 : ILevelHandler::MainPlaneZ - 100);
		}
		return (std::uint16_t)(_layers[index].Description.Depth + 1);
	}

	void TileMap::DrawDebris(RenderQueue& renderQueue)
	{
		// Extended: the script sprites of this frame are drawn as debris that does not move; they join the list only
		// while it is drawn, so the debris update never sees them
		std::size_t debrisCount = _debrisList.size();
		for (const auto& sprite : _scriptSprites) {
			_debrisList.push_back(sprite);
		}
		DrawDebrisList(renderQueue);
		_debrisList.erase(_debrisList.begin() + debrisCount, _debrisList.end());
	}

	void TileMap::DrawDebrisList(RenderQueue& renderQueue)
	{
		ZoneScopedNC("Debris", 0xA09359);

		constexpr float MaxDebrisSize = 128.0f;

		Rectf viewportRect = RenderResources::GetCurrentViewport()->GetCullingRect();
		viewportRect.X -= MaxDebrisSize;
		viewportRect.Y -= MaxDebrisSize;
		viewportRect.W += MaxDebrisSize * 2.0f;
		viewportRect.H += MaxDebrisSize * 2.0f;

#if defined(TILEMAP_USE_SINGLE_DRAW)
		// Particles are aggregated exactly like a tile layer is: everything that has to stay per command - the
		// texture, the palette row, the blending and the depth - becomes a group key, and everything else (the
		// rotated corners, the UVs, the fading alpha) goes into the vertex stream. A death burst is one sprite at
		// one depth, so the whole effect ends up as a single draw instead of one command per particle.
		_debrisMeshGroups.clear();

		for (const auto& debris : _debrisList) {
			if (!viewportRect.Contains(debris.Pos)) {
				continue;
			}

			const bool additiveBlending = ((debris.Flags & DebrisFlags::AdditiveBlending) == DebrisFlags::AdditiveBlending);
			std::int32_t verticesIndex = -1;
			// A handful of groups at most (the burst, the tile debris, the weather), so a linear scan beats a map
			for (auto& group : _debrisMeshGroups) {
				if (group.DiffuseTexture == debris.DiffuseTexture && group.PaletteOffset == debris.PaletteOffset &&
					group.Depth == debris.Depth && group.AdditiveBlending == additiveBlending) {
					verticesIndex = group.VerticesIndex;
					break;
				}
			}
			if (verticesIndex < 0) {
				verticesIndex = RentMeshVertices();
				_debrisMeshGroups.push_back({ debris.DiffuseTexture, debris.PaletteOffset, debris.Depth,
					additiveBlending, verticesIndex });
			}

			AppendDebrisQuad(_meshVertices[verticesIndex], debris);
		}

		for (const auto& group : _debrisMeshGroups) {
			// Indexed sprite debris is recolored at draw time through the palette shader; baked debris (a tileset
			// texture, for instance) carries its colors already and uses the plain mesh shader
			const bool indexed = (group.PaletteOffset >= 0);
			EmitMesh(renderQueue, _meshVertices[group.VerticesIndex], *group.DiffuseTexture, indexed,
				(std::uint16_t)(indexed ? group.PaletteOffset : 0), Vector4f(1.0f, 1.0f, 1.0f, 1.0f),
				group.Depth, RenderCommand::Type::Particle, group.AdditiveBlending);
		}
#else
		// Constant for every debris of the frame, so resolved once instead of per particle
		auto& resolver = ContentResolver::Get();
		Texture* paletteTexture = resolver.GetPaletteTexture();

		for (const auto& debris : _debrisList) {
			if (!viewportRect.Contains(debris.Pos)) {
				continue;
			}

			// Backstop for the command pool the loop rents from: it grows to its high-water mark and one slot is
			// ~840 bytes, so the consoles refuse to draw beyond the budget rather than risk the heap. The live
			// count is already capped, this only bites when several viewports draw the same particles.
			if (MaxPooledRenderCommands > 0 && _renderCommandsCount >= MaxPooledRenderCommands) {
				break;
			}

			// Indexed sprite debris is recolored at draw time through the palette shader; baked debris stays
			// on Sprite. Renting with that choice picks the same shader ConfigureSpriteShader() would, and
			// hands back the instance uniforms already resolved - an exploding enemy emits hundreds of these
			// in one frame, so a by-name lookup per uniform per debris is worth avoiding.
			bool debrisIndexed = (debris.PaletteOffset >= 0);
			TileCommandUniforms* commandUniforms;
			auto command = RentRenderCommand(LayerRendererType::Default, debrisIndexed, &commandUniforms);
			command->SetType(RenderCommand::Type::Particle);

			if ((debris.Flags & DebrisFlags::AdditiveBlending) == DebrisFlags::AdditiveBlending) {
				command->GetMaterial().SetBlendingFactors(BlendingFactor::SrcAlpha, BlendingFactor::One);
			} else {
				command->GetMaterial().SetBlendingFactors(BlendingFactor::SrcAlpha, BlendingFactor::OneMinusSrcAlpha);
			}

			commandUniforms->TexRect->SetFloatValue(debris.TexScaleX, debris.TexBiasX, debris.TexScaleY, debris.TexBiasY);
			commandUniforms->SpriteSize->SetFloatValue(debris.Size.X, debris.Size.Y);
			commandUniforms->Color->SetFloatVector(Colorf(1.0f, 1.0f, 1.0f, debris.Alpha).Data());

			// Translation * RotationZ * Scaling * Translation, composed directly. Chaining the four
			// operations meant three 4x4 multiplies per particle - and a burst of debris is hundreds of
			// them in one frame - where the result is just a scaled rotation plus an offset origin.
			const float c = std::cos(debris.Angle);
			const float s = std::sin(debris.Angle);
			const float ns = std::sin(-debris.Angle);	// Never "-s", see the note in Matrix4x4::RotationZ()
			const float xx = c * debris.Scale, xy = s * debris.Scale;
			const float yx = ns * debris.Scale, yy = c * debris.Scale;
			const float localX = debris.FrameOffset.X - debris.Size.X * 0.5f;
			const float localY = debris.FrameOffset.Y - debris.Size.Y * 0.5f;
			command->SetTransformation(Matrix4x4f(
				Vector4f(xx, xy, 0.0f, 0.0f),
				Vector4f(yx, yy, 0.0f, 0.0f),
				Vector4f(0.0f, 0.0f, 1.0f, 0.0f),
				Vector4f(debris.Pos.X + xx * localX + yx * localY,
					debris.Pos.Y + xy * localX + yy * localY, 0.0f, 1.0f)));
			command->SetLayer(debris.Depth);
			command->GetMaterial().SetTexture(0, *debris.DiffuseTexture);
			if (debrisIndexed) {
				if (paletteTexture != nullptr) {
					command->GetMaterial().SetTexture(1, *paletteTexture);
				}
				if (commandUniforms->PaletteOffset != nullptr) {
					commandUniforms->PaletteOffset->SetFloatValue((float)debris.PaletteOffset);
				}
			}

			renderQueue.AddCommand(command);
		}
#endif
	}

	bool TileMap::GetTrigger(std::uint8_t triggerId)
	{
		return _triggerState[triggerId];
	}

	void TileMap::SetTrigger(std::uint8_t triggerId, bool newState)
	{
		if (_triggerState[triggerId] == newState) {
			return;
		}

		_triggerState.set(triggerId, newState);

		// Go through all tiles and update any that are influenced by this trigger
		Vector2i layoutSize = _layers[_sprLayerIndex].LayoutSize;
		std::int32_t n = layoutSize.X * layoutSize.Y;
		for (std::int32_t i = 0; i < n; i++) {
			LayerTile& tile = _layers[_sprLayerIndex].Layout[i];
			if (tile.DestructType == TileDestructType::Trigger && tile.TileParams == triggerId) {
				if (tile.DestructAnimation >= _animatedTilesOffset) {
					if (_animatedTiles[tile.DestructAnimation - _animatedTilesOffset].Tiles.size() > 1) {
						tile.DestructFrameIndex = (newState ? 1 : 0);
						tile.TileID = _animatedTiles[tile.DestructAnimation - _animatedTilesOffset].Tiles[tile.DestructFrameIndex].TileID;
					}
				} else {
					tile.DestructFrameIndex = (newState ? 1 : 0);
					tile.TileID = (newState ? std::uint16_t(0) /*Empty*/ : std::uint16_t(tile.DestructAnimation));
				}
			}
		}
	}

	Vector2i TileMap::GetLayerSize(std::int32_t layerIndex) const
	{
		if (layerIndex < 0 || layerIndex >= (std::int32_t)_layers.size()) {
			return {};
		}
		return _layers[layerIndex].LayoutSize;
	}

	std::uint16_t TileMap::GetTile(std::int32_t layerIndex, std::int32_t x, std::int32_t y) const
	{
		if (layerIndex < 0 || layerIndex >= (std::int32_t)_layers.size()) {
			return 0;
		}

		const TileMapLayer& layer = _layers[layerIndex];
		if (x < 0 || y < 0 || x >= layer.LayoutSize.X || y >= layer.LayoutSize.Y) {
			return 0;
		}

		const LayerTile& tile = layer.Layout[y * layer.LayoutSize.X + x];

		std::uint16_t result;
		if (tile.TileID >= (std::int32_t)_animatedTilesOffset) {
			result = (std::uint16_t)((tile.TileID - _animatedTilesOffset) & TileIndexMask) | TileFlagAnimated;
		} else {
			result = (std::uint16_t)(tile.TileID & TileIndexMask);
		}
		if ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX) {
			result |= TileFlagFlipX;
		}
		if ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY) {
			result |= TileFlagFlipY;
		}
		return result;
	}

	bool TileMap::SetTile(std::int32_t layerIndex, std::int32_t x, std::int32_t y, std::uint16_t tileValue)
	{
		if (layerIndex < 0 || layerIndex >= (std::int32_t)_layers.size()) {
			return false;
		}

		TileMapLayer& layer = _layers[layerIndex];
		if (x < 0 || y < 0 || x >= layer.LayoutSize.X || y >= layer.LayoutSize.Y) {
			return false;
		}

		std::int32_t layoutIndex = y * layer.LayoutSize.X + x;
		LayerTile& tile = layer.Layout[layoutIndex];

		// A script can overwrite any tile, including one the checkpoint scan didn't consider mutable, so the
		// value it replaces has to join the checkpoint - otherwise a rollback would keep the scripted tile
		if (_hasRollbackCheckpoint && layerIndex == _sprLayerIndex) {
			SaveTileForRollback((std::uint32_t)layoutIndex, tile);
		}

		std::uint16_t tileIndex = (tileValue & TileIndexMask);
		if ((tileValue & TileFlagAnimated) == TileFlagAnimated) {
			tile.TileID = (std::uint16_t)(_animatedTilesOffset + tileIndex);
		} else {
			tile.TileID = tileIndex;
		}

		// Replace just the flip flags, preserving collision/other flags (e.g., OneWay)
		std::uint8_t flags = (std::uint8_t)tile.Flags & ~(std::uint8_t)(LayerTileFlags::FlipX | LayerTileFlags::FlipY);
		if ((tileValue & TileFlagFlipX) == TileFlagFlipX) {
			flags |= (std::uint8_t)LayerTileFlags::FlipX;
		}
		if ((tileValue & TileFlagFlipY) == TileFlagFlipY) {
			flags |= (std::uint8_t)LayerTileFlags::FlipY;
		}
		tile.Flags = (LayerTileFlags)flags;
		return true;
	}

	void TileMap::SaveTileForRollback(std::uint32_t tileIndex, const LayerTile& tile)
	{
		// Binary search keeps the list sorted by index and doubles as the duplicate check: only the first
		// saved value of a tile is its checkpoint value, later overwrites must not replace it
		std::size_t lo = 0, hi = _sprLayerForRollback.size();
		while (lo < hi) {
			std::size_t mid = lo + (hi - lo) / 2;
			if (_sprLayerForRollback[mid].TileIndex < tileIndex) {
				lo = mid + 1;
			} else {
				hi = mid;
			}
		}

		if (lo < _sprLayerForRollback.size() && _sprLayerForRollback[lo].TileIndex == tileIndex) {
			return;
		}

		_sprLayerForRollback.insert(_sprLayerForRollback.begin() + lo, RollbackTile { tileIndex, tile });
	}

	void TileMap::CreateCheckpointForRollback()
	{
		// Only tiles that can still change are saved, in ascending index order. A destructible tile moves its
		// ID, frame index, params, flags and (when it collapses) its destruct type; every other tile is fixed
		// for the level's lifetime unless a script overwrites it, which SetTile() records as it happens. And a
		// destruct type is only ever cleared, never gained, so this set cannot grow behind our back.
		auto& sprLayer = _layers[_sprLayerIndex];
		std::int32_t layoutSize = sprLayer.LayoutSize.X * sprLayer.LayoutSize.Y;
		const LayerTile* layout = sprLayer.Layout.get();

		_sprLayerForRollback.clear();
		for (std::int32_t i = 0; i < layoutSize; i++) {
			if (layout[i].DestructType != TileDestructType::None) {
				_sprLayerForRollback.push_back(RollbackTile { (std::uint32_t)i, layout[i] });
			}
		}
		_hasRollbackCheckpoint = true;

		std::memcpy(_triggerStateForRollback.data(), _triggerState.data(), _triggerState.sizeInBytes());
	}

	void TileMap::RollbackToCheckpoint()
	{
		if (!_hasRollbackCheckpoint) {
			return;
		}

		LayerTile* layout = _layers[_sprLayerIndex].Layout.get();
		for (const auto& saved : _sprLayerForRollback) {
			layout[saved.TileIndex] = saved.Tile;
		}

		std::memcpy(_triggerState.data(), _triggerStateForRollback.data(), _triggerState.sizeInBytes());
	}

	void TileMap::InitializeFromStream(Stream& src)
	{
		std::int32_t layoutSize = src.ReadVariableInt32();
		if (layoutSize == -1) {
			return;
		}

		DEATH_ASSERT(_sprLayerIndex != -1, "Sprite layer not defined", );
		
		auto& spriteLayer = _layers[_sprLayerIndex];
		std::int32_t realLayoutSize = spriteLayer.LayoutSize.X * spriteLayer.LayoutSize.Y;
		DEATH_ASSERT(layoutSize == realLayoutSize, "Layout size mismatch", );

		for (std::int32_t i = 0; i < layoutSize; i++) {
			auto& tile = spriteLayer.Layout[i];
			tile.DestructFrameIndex = std::int16_t(src.ReadVariableInt32());
			if (tile.DestructAnimation >= 0) {
				if (tile.DestructAnimation >= _animatedTilesOffset) {
					if (tile.DestructAnimation - _animatedTilesOffset < (std::int32_t)_animatedTiles.size()) {
						auto& anim = _animatedTiles[tile.DestructAnimation - _animatedTilesOffset];
						std::int32_t max = (std::int32_t)anim.Tiles.size() - 2;
						if (tile.DestructFrameIndex > max) {
							LOGW("Serialized tile {} with animation frame {} is out of range", i, tile.DestructFrameIndex);
							tile.DestructFrameIndex = std::int16_t(max);
						}
						if (tile.DestructFrameIndex < 0) {
							LOGW("Serialized tile {} with animation frame {} is out of range", i, tile.DestructFrameIndex);
							tile.DestructFrameIndex = 0;
						}
						tile.TileID = anim.Tiles[tile.DestructFrameIndex].TileID;
					} else {
						LOGW("Invalid animated tile ID {}", tile.DestructAnimation);
					}
				} else {
					if (tile.DestructFrameIndex >= 1) {
						tile.DestructFrameIndex = 1;
						tile.TileID = 0; // Empty tile
					}
				}
			}
		}

		src.Read(_triggerState.data(), _triggerState.sizeInBytes());
	}

	void TileMap::SerializeResumableToStream(Stream& dest, bool fromCheckpoint)
	{
		if (_sprLayerIndex == -1) {
			dest.WriteValue<std::int32_t>(-1);
			return;
		}

		auto& spriteLayer = _layers[_sprLayerIndex];
		std::int32_t layoutSize = spriteLayer.LayoutSize.X * spriteLayer.LayoutSize.Y;
		const LayerTile* layout = spriteLayer.Layout.get();
		dest.WriteVariableInt32(layoutSize);

		if (fromCheckpoint && _hasRollbackCheckpoint) {
			// A tile missing from the checkpoint hasn't changed since it was taken, so the live layer already
			// holds its checkpoint value; the saved ones are merged in by index, the list being sorted
			std::size_t next = 0;
			for (std::int32_t i = 0; i < layoutSize; i++) {
				if (next < _sprLayerForRollback.size() && _sprLayerForRollback[next].TileIndex == (std::uint32_t)i) {
					dest.WriteVariableInt32(_sprLayerForRollback[next].Tile.DestructFrameIndex);
					next++;
				} else {
					dest.WriteVariableInt32(layout[i].DestructFrameIndex);
				}
			}

			dest.Write(_triggerStateForRollback.data(), _triggerStateForRollback.sizeInBytes());
		} else {
			for (std::int32_t i = 0; i < layoutSize; i++) {
				dest.WriteVariableInt32(layout[i].DestructFrameIndex);
			}

			dest.Write(_triggerState.data(), _triggerState.sizeInBytes());
		}
	}

	void TileMap::RenderTexturedBackground(RenderQueue& renderQueue, const Rectf& cullingRect, Vector2f viewCenter, TileMapLayer& layer, float x, float y)
	{
		auto target = _texturedBackgroundPass._target.get();
		if (_customTexture != nullptr && _customTextureLayer >= 0 && _customTextureLayer < (std::int32_t)_layers.size() && &_layers[_customTextureLayer] == &layer) {
			target = _customTexture.get();
		}
		if (target == nullptr) {
			return;
		}

		auto* command = RentRenderCommand(layer.Description.RendererType);

		auto* instanceBlock = command->GetInstanceBlock();
		instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(1.0f, 0.0f, 1.0f, 0.0f);
		instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue((float)cullingRect.W, (float)cullingRect.H);
		instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf(1.0f, 1.0f, 1.0f, 1.0f).Data());

		command->GetMaterial().Uniform("uViewSize")->SetFloatValue((float)cullingRect.W, (float)cullingRect.H);
		command->GetMaterial().Uniform("uCameraPos")->SetFloatVector(viewCenter.Data());
		command->GetMaterial().Uniform("uShift")->SetFloatValue(x, y);
		command->GetMaterial().Uniform("uHorizonColor")->SetFloatVector(layer.Description.Color.Data());

		command->SetTransformation(Matrix4x4f::Translation(cullingRect.X, cullingRect.Y, 0.0f));
		command->SetLayer(layer.Description.Depth);
		command->GetMaterial().SetTexture(*target);

		renderQueue.AddCommand(command);
	}

	void TileMap::PruneTilesetAtlas()
	{
		if (!PruneAtlasToUsedTiles || _tileSets.size() != 1 || _tileSets[0].Data == nullptr) {
			// More than one part means the level brought its own extra tiles (MLLE); the ids then span several
			// sets and the mapping below would not describe them, so those are left whole
			return;
		}
		if (_tilesOverridden) {
			// The level's per-tile overrides (MLLE) were already patched into this atlas and its masks;
			// rebuilding from the source sheet would silently revert them - both the graphics and the
			// collision - so such a level keeps its whole atlas
			return;
		}

		const std::int32_t tileCount = _tileSets[0].Data->TileCount;
		if (tileCount <= 0) {
			return;
		}

		BitArray used(ValueInit, tileCount);
		const auto mark = [&](std::int32_t id) {
			if (id >= 0 && id < tileCount) {
				used.set(id);
			}
		};

		// Deliberately more generous than the layers alone: every frame of every animated tile is kept even if
		// nothing points at that animation yet (a trigger or a script can start using it later), and so is the
		// caption tile and tile 0. What cannot be covered is a script calling SetTile() with an id this level
		// never mentions - that one maps to the blank slot and draws EMPTY while its collision mask (indexed
		// by the original id) still applies, so it would be invisible but solid; the reserve exists to at
		// least make that deterministic rather than sampling a neighbour.
		mark(0);
		mark(_captionTileId);
		for (auto& anim : _animatedTiles) {
			for (auto& frame : anim.Tiles) {
				mark(frame.TileID);
			}
		}
		for (auto& layer : _layers) {
			if (layer.Layout == nullptr) {
				continue;
			}
			const std::int32_t count = layer.LayoutSize.X * layer.LayoutSize.Y;
			for (std::int32_t i = 0; i < count; i++) {
				const LayerTile& tile = layer.Layout[i];
				if (tile.TileID < _animatedTilesOffset) {
					mark(tile.TileID);
				}
			}
		}

		std::int32_t distinct = 0;
		for (std::int32_t i = 0; i < tileCount; i++) {
			distinct += (used[i] ? 1 : 0);
		}
		if (distinct >= tileCount) {
			return;	// Nothing to gain
		}

		// The whole atlas goes before the packed one is built, so only one of the two is ever resident - which
		// is the point of doing this at all. The source sheet is read again for it; that is one more pass over
		// the cartridge at load time in exchange for the memory for the rest of the level.
		const String path = _tileSetPath;
		const std::uint16_t captionTileId = _captionTileId;
		_tileSets[0].Data = nullptr;

		auto pruned = ContentResolver::Get().RequestTileSet(path, captionTileId, false, nullptr, &used);
		if (pruned == nullptr) {
			// The old atlas is already gone (freeing it first is the point), so there is nothing to fall
			// back to in place - retry the plain unpruned request once before giving up
			LOGE("Cannot repack tileset \"{}\", reloading it whole", path);
			pruned = ContentResolver::Get().RequestTileSet(path, captionTileId, false);
			if (pruned == nullptr) {
				// Every lookup now reports a missing tile instead of walking a null tileset; the level is
				// unplayable either way, but it fails as empty layers rather than as a crash
				LOGE("Cannot reload tileset \"{}\", the level has no tiles to draw", path);
				_tileSets[0].Count = 0;
				return;
			}
		} else {
			LOGI("Tileset \"{}\" repacked to the {} of {} tiles this level references", path, distinct, tileCount);
		}

		_tileSets[0].Data = Death::move(pruned);
		_tileSets[0].Count = _tileSets[0].Data->TileCount;
	}

	void TileMap::OnInitializeViewport()
	{
		if ((SupportsTexturedBackground || SupportsTexturedBackgroundCircle) && _texturedBackgroundLayer != -1) {
			// Skipped entirely when unsupported, which also saves the pass's render target
			_texturedBackgroundPass.Initialize();
		}
	}

	void TileMap::RefreshTexturedBackground()
	{
		// As JJ2+ 6.6d (plus.dll 0x1026e340): the picture is made again from the layer's tiles of the time; the pass
		// that drew it once (it leaves the chain when nothing in it is animated) draws once more
#if !defined(DOXYGEN_GENERATING_OUTPUT)
		auto* view = _texturedBackgroundPass._view.get();
		if (view == nullptr) {
			return;
		}
		auto& chain = Viewport::GetChain();
		for (auto* item : chain) {
			if (item == view) {
				return;
			}
		}
		chain.push_back(view);
#endif
	}

	TileSet* TileMap::ResolveTileSet(std::int32_t& tileId)
	{
		for (auto& tileSetPart : _tileSets) {
			if (tileId < tileSetPart.Count) {
				tileId += tileSetPart.Offset;
				return tileSetPart.Data.get();
			}

			tileId -= tileSetPart.Count;
		}

		return nullptr;
	}

	std::int32_t TileMap::ResolveTileID(const LayerTile& tile) const
	{
		std::int32_t tileId = tile.TileID;
		if (tileId >= _animatedTilesOffset) {
			tileId -= _animatedTilesOffset;
			if (tileId >= (std::int32_t)_animatedTiles.size()) {
				return 0;
			}
			auto& animTile = _animatedTiles[tileId];
			tileId = animTile.Tiles[animTile.CurrentTileIdx].TileID;
		}

		return tileId;
	}

	void TileMap::TexturedBackgroundPass::Initialize()
	{
		bool notInitialized = (_view == nullptr);

		if (notInitialized) {
			Vector2i layoutSize = _owner->_layers[_owner->_texturedBackgroundLayer].LayoutSize;
			std::int32_t width = layoutSize.X * TileSet::DefaultTileSize;
			std::int32_t height = layoutSize.Y * TileSet::DefaultTileSize;

			_camera = std::make_unique<Camera>();
			_camera->SetOrthoProjection(0.0f, (float)width, 0.0f, (float)height);
			_camera->SetView(0, 0, 0, 1);
			_target = std::make_unique<Texture>(nullptr, Texture::ColorTargetFormat, width, height);
			_view = std::make_unique<Viewport>(_target.get(), Viewport::DepthStencilFormat::None);
			_view->SetRootNode(this);
			_view->SetCamera(_camera.get());
			//_view->setClearMode(Viewport::ClearMode::Never);
			_target->SetMagFiltering(SamplerFilter::Linear);
			_target->SetWrap(SamplerWrapping::Repeat);

			// Prepare render commands
			std::int32_t renderCommandCount = (width * height) / (TileSet::DefaultTileSize * TileSet::DefaultTileSize);
			_renderCommands.reserve(renderCommandCount);
			for (std::int32_t i = 0; i < renderCommandCount; i++) {
				std::unique_ptr<RenderCommand>& command = _renderCommands.emplace_back(std::make_unique<RenderCommand>());
				command->GetMaterial().SetShaderProgramType(Material::ShaderProgramType::Sprite);
				command->GetMaterial().ReserveUniformsDataMemory();
				command->GetGeometry().SetDrawParameters(PrimitiveType::TriangleStrip, 0, 4);

				auto* textureUniform = command->GetMaterial().Uniform(Material::TextureUniformName);
				if (textureUniform && textureUniform->GetIntValue(0) != 0) {
					textureUniform->SetIntValue(0); // GL_TEXTURE0
				}
			}
		}

		Viewport::GetChain().push_back(_view.get());
	}

	bool TileMap::TexturedBackgroundPass::OnDraw(RenderQueue& renderQueue)
	{
		TileMapLayer& layer = _owner->_layers[_owner->_texturedBackgroundLayer];
		Vector2i layoutSize = layer.LayoutSize;

		std::int32_t renderCommandIndex = 0;
		bool isAnimated = false;

		for (std::int32_t y = 0; y < layoutSize.Y; y++) {
			for (std::int32_t x = 0; x < layoutSize.X; x++) {
				LayerTile& tile = layer.Layout[x + y * layer.LayoutSize.X];

				std::int32_t tileId = _owner->ResolveTileID(tile);
				if (tileId == 0) {
					continue;
				}
				TileSet* tileSet = _owner->ResolveTileSet(tileId);
				if (tileSet == nullptr) {
					continue;
				}

				// Rebase into the containing texture chunk (a no-op single-texture lookup normally)
				Texture* tileTexture = tileSet->ResolveTextureDiffuse(tileId);
				if DEATH_UNLIKELY(tileTexture == nullptr) {
					continue;
				}

				auto command = _renderCommands[renderCommandIndex++].get();
				// Indexed tilesets bake their colors into the background render target through the palette shader
				ContentResolver::Get().ConfigureSpriteShader(*command, tileSet->IsIndexed);

				Vector2i texSize = tileTexture->GetSize();
				float texScaleX = TileSet::DefaultTileSize / float(texSize.X);
				float texBiasX = ((tileId % tileSet->TilesPerRow) * (TileSet::DefaultTileSize + 2.0f) + 1.0f) / float(texSize.X);
				float texScaleY = TileSet::DefaultTileSize / float(texSize.Y);
				float texBiasY = ((tileId / tileSet->TilesPerRow) * (TileSet::DefaultTileSize + 2.0f) + 1.0f) / float(texSize.Y);

				// TODO: Flip normal map somehow
				if ((tile.Flags & LayerTileFlags::FlipX) == LayerTileFlags::FlipX) {
					texBiasX += texScaleX;
					texScaleX *= -1;
				}
				if ((tile.Flags & LayerTileFlags::FlipY) == LayerTileFlags::FlipY) {
					texBiasY += texScaleY;
					texScaleY *= -1;
				}

				auto instanceBlock = command->GetInstanceBlock();
				instanceBlock->GetUniform(Material::TexRectUniformName)->SetFloatValue(texScaleX, texBiasX, texScaleY, texBiasY);
				instanceBlock->GetUniform(Material::SpriteSizeUniformName)->SetFloatValue(TileSet::DefaultTileSize, TileSet::DefaultTileSize);
				instanceBlock->GetUniform(Material::ColorUniformName)->SetFloatVector(Colorf::White.Data());

				command->SetTransformation(Matrix4x4f::Translation(x * TileSet::DefaultTileSize, y * TileSet::DefaultTileSize, 0.0f));
				ContentResolver::Get().BindSpritePalette(*command, *tileTexture, tileSet->IsIndexed, 0);

				renderQueue.AddCommand(command);
			}
		}

		if (!isAnimated && _alreadyRendered) {
			// If it's not animated, it can be rendered only once
			auto& chain = Viewport::GetChain();
			for (std::int32_t i = std::int32_t(chain.size()) - 1; i >= 0; i--) {
				auto& item = chain[i];
				if (item == _view.get()) {
					chain.erase(&item);
					break;
				}
			}
		}

		_alreadyRendered = true;
		return true;
	}
}
namespace Jazz2::Tiles
{
	namespace
	{
		struct Fnv64 {
			std::uint64_t H = 0xcbf29ce484222325ULL;
			void Bytes(const void* p, std::size_t n) {
				auto* b = (const std::uint8_t*)p;
				for (std::size_t i = 0; i < n; i++) { H ^= b[i]; H *= 0x100000001b3ULL; }
			}
			void U8(std::uint8_t v) { Bytes(&v, 1); }
			void U16(std::uint16_t v) { std::uint8_t b[2] = { std::uint8_t(v), std::uint8_t(v >> 8) }; Bytes(b, 2); }
			void U32(std::uint32_t v) { U16(std::uint16_t(v)); U16(std::uint16_t(v >> 16)); }
		};
	}

	void TileMap::DumpDestructionForTest(std::FILE* f)
	{
		if (_sprLayerIndex == -1) {
			return;
		}
		struct Lcg {
			std::uint32_t S = 31337;
			std::uint32_t Next() { S = S * 1664525u + 1013904223u; return S >> 8; }
		} rng;
		Vector2i size = _layers[_sprLayerIndex].LayoutSize;
		std::int32_t w = size.X * TileSet::DefaultTileSize, h = size.Y * TileSet::DefaultTileSize;
		Fnv64 hq;
		std::int32_t empty = 0, destroyed = 0;
		for (std::int32_t i = 0; i < 40000; i++) {
			float x = (float)(rng.Next() % (std::uint32_t)(w * 4)) * 0.25f - 8.0f;
			float y = (float)(rng.Next() % (std::uint32_t)(h * 4)) * 0.25f - 8.0f;
			float bw = 1.0f + (float)(rng.Next() % 160) * 0.25f;
			float bh = 1.0f + (float)(rng.Next() % 160) * 0.25f;
			TileCollisionParams params = {};
			std::uint32_t r = rng.Next();
			if (r & 1) params.DestructType |= TileDestructType::Weapon;
			if (r & 2) params.DestructType |= TileDestructType::Speed;
			if (r & 4) params.DestructType |= TileDestructType::Collapse;
			if (r & 8) params.DestructType |= TileDestructType::Special;
			if (r & 16) params.DestructType |= TileDestructType::VerticalMove;
			if ((r & 0xE0) == 0) params.DestructType |= TileDestructType::IgnoreSolidTiles;
			params.Downwards = ((r & 0x100) != 0);
			std::uint32_t weapon = rng.Next() % 9;
			// (no Freezer: a frozen tile spawns an ice block, which needs a running level)
			params.UsedWeaponType = (WeaponType)(weapon == 2 ? 0 : weapon);
			params.WeaponStrength = (std::int32_t)(rng.Next() % 4);
			params.Speed = (float)(rng.Next() % 20);
			bool isEmpty = IsTileEmpty(AABBf(x, y, x + bw, y + bh), params);
			empty += (isEmpty ? 1 : 0);
			destroyed += params.TilesDestroyed;
			hq.U8(isEmpty ? 1 : 0);
			hq.U32((std::uint32_t)params.TilesDestroyed);
			hq.U32((std::uint32_t)params.WeaponStrength);
			if (i % 50 == 49) {
				OnUpdate(1.0f + (float)(rng.Next() % 4) * 0.5f);
			}
			if (i % 5000 == 4999) {
				Fnv64 hl;
				auto* layout = _layers[_sprLayerIndex].Layout.get();
				for (std::int32_t j = 0; j < size.X * size.Y; j++) {
					auto& t = layout[j];
					hl.U16(t.TileID); hl.U16(t.TileParams); hl.U16((std::uint16_t)t.DestructFrameIndex);
					hl.U8((std::uint8_t)t.Flags); hl.U8((std::uint8_t)t.DestructType);
				}
				std::fprintf(f, "destroy %d empty %d destroyed %d collapsing %d rng %016llx q %016llx layout %016llx\n", i + 1, empty, destroyed,
					(std::int32_t)_activeCollapsingTiles.size(), (unsigned long long)Random().GetState(),
					(unsigned long long)hq.H, (unsigned long long)hl.H);
			}
		}
	}

	void TileMap::DumpForTest(std::FILE* f) const
	{
		for (std::size_t i = 0; i < _tileSets.size(); i++) {
			auto& part = _tileSets[i];
			Fnv64 h;
			std::int32_t count = (part.Data != nullptr ? part.Data->TileCount : 0);
			for (std::int32_t t = 0; t < count; t++) {
				h.Bytes(part.Data->GetTileMask(t), TileSet::MaskBytesPerTile);
			}
			std::fprintf(f, "tileset %d offset %d count %d tiles %d mask %016llx\n", (int)i, part.Offset, part.Count, count, (unsigned long long)h.H);
		}
		Fnv64 ha;
		for (auto& a : _animatedTiles) {
			std::uint32_t d; float fd = a.FrameDuration; std::memcpy(&d, &fd, 4);
			ha.U32(d); ha.U16(a.Delay); ha.U16(a.DelayJitter); ha.U8(a.IsPingPong ? 1 : 0); ha.U16(a.PingPongDelay);
			ha.U32((std::uint32_t)a.Tiles.size());
			for (auto& t : a.Tiles) ha.U16(t.TileID);
		}
		std::fprintf(f, "animated %u %d %016llx\n", _animatedTilesOffset, (int)_animatedTiles.size(), (unsigned long long)ha.H);
		std::fprintf(f, "sprite %d\n", _sprLayerIndex);
		for (std::size_t i = 0; i < _layers.size(); i++) {
			auto& l = _layers[i];
			Fnv64 h;
			std::int32_t n = l.LayoutSize.X * l.LayoutSize.Y;
			for (std::int32_t k = 0; k < n; k++) {
				auto& t = l.Layout[k];
				h.U16(t.TileID); h.U16(t.TileParams); h.U16((std::uint16_t)t.DestructAnimation); h.U16((std::uint16_t)t.DestructFrameIndex);
				h.U8((std::uint8_t)t.Flags); h.U8(t.Alpha); h.U8((std::uint8_t)t.HasSuspendType); h.U8((std::uint8_t)t.DestructType);
			}
			auto& d = l.Description;
			std::uint32_t sx, sy; std::memcpy(&sx, &d.SpeedX, 4); std::memcpy(&sy, &d.SpeedY, 4);
			std::fprintf(f, "layer %d %dx%d visible %d depth %d speed %08x %08x repeat %d %d tiles %016llx\n", (int)i, l.LayoutSize.X, l.LayoutSize.Y,
				l.Visible ? 1 : 0, (int)d.Depth, sx, sy, d.RepeatX ? 1 : 0, d.RepeatY ? 1 : 0, (unsigned long long)h.H);
		}
	}

	void TileMap::DumpCollisionForTest(std::FILE* f)
	{
		// The same queries in the same order as the Rust side (jazz2-core tiles::dump_collision). The boxes
		// carry no destruction flags, so nothing in the level changes.
		struct Lcg {
			std::uint32_t S = 12345;
			std::uint32_t Next() { S = S * 1664525u + 1013904223u; return S >> 8; }
		} rng;
		Vector2i size = (_sprLayerIndex == -1 ? Vector2i(0, 0) : _layers[_sprLayerIndex].LayoutSize);
		std::int32_t w = size.X * TileSet::DefaultTileSize, h = size.Y * TileSet::DefaultTileSize;

		Fnv64 ht;
		for (std::int32_t ty = -2; ty < size.Y + 2; ty++) {
			for (std::int32_t tx = -2; tx < size.X + 2; tx++) {
				std::uint16_t b = (IsTileEmpty(tx, ty) ? 1 : 0) | (IsTileDestructible(tx, ty) ? 2 : 0) | (IsTileOneWay(tx, ty) ? 4 : 0) |
					(IsTilePartiallySolid(tx, ty) ? 8 : 0) | (IsTileTrigger(tx, ty) ? 16 : 0) |
					(IsTileCornerEmpty(tx, ty, -1, -1) ? 32 : 0) | (IsTileCornerEmpty(tx, ty, 1, -1) ? 64 : 0) |
					(IsTileCornerEmpty(tx, ty, -1, 1) ? 128 : 0) | (IsTileCornerEmpty(tx, ty, 1, 1) ? 256 : 0);
				ht.U16(b);
			}
		}
		std::fprintf(f, "ctiles %016llx\n", (unsigned long long)ht.H);

		Fnv64 hp;
		for (std::int32_t y = -9; y < h + 9; y += 7) {
			for (std::int32_t x = -9; x < w + 9; x += 7) {
				std::uint8_t b = (IsTilePointEmpty(x, y, false) ? 1 : 0) | (IsTilePointEmpty(x, y, true) ? 2 : 0) |
					(std::uint8_t(GetTileSuspendState(x + 0.5f, y + 0.25f)) << 2);
				hp.U8(b);
			}
		}
		std::fprintf(f, "cpoints %016llx\n", (unsigned long long)hp.H);

		Fnv64 ha;
		for (std::int32_t i = 0; i < 200000; i++) {
			std::uint32_t r1 = rng.Next(), r2 = rng.Next(), r3 = rng.Next(), r4 = rng.Next(), r5 = rng.Next();
			float l = (float)((std::int32_t)(r1 % std::uint32_t(w + 64)) - 32) + (float)(r2 & 3) * 0.25f;
			float t = (float)((std::int32_t)(r3 % std::uint32_t(h + 64)) - 32) + (float)((r2 >> 2) & 3) * 0.25f;
			float r = l + (float)(1 + r4 % 64) + (float)((r2 >> 4) & 3) * 0.25f;
			float bm = t + (float)(1 + r5 % 64) + (float)((r2 >> 6) & 3) * 0.25f;
			TileCollisionParams params = { TileDestructType::None, ((r2 >> 8) & 1) != 0, WeaponType::Blaster, 0, 0.0f, 0 };
			AABBf box(l, t, r, bm);
			bool empty = IsTileEmpty(box, params);
			bool destroy = CanBeDestroyed(box, params);
			ha.U8((empty ? 1 : 0) | (destroy ? 2 : 0));
		}
		std::fprintf(f, "caabb %016llx\n", (unsigned long long)ha.H);

		Fnv64 hs;
		for (std::int32_t i = 0; i < 50000; i++) {
			std::uint32_t r1 = rng.Next(), r2 = rng.Next(), r3 = rng.Next(), r4 = rng.Next(), r5 = rng.Next();
			float x = (float)(r1 % std::uint32_t(w + 1)) + (float)(r2 & 1) * 0.5f;
			float y = (float)(r3 % std::uint32_t(h + 1)) + (float)((r2 >> 1) & 1) * 0.5f;
			Vector2f snap;
			SuspendType type = GetTileSuspendState(x, y, (float)(r4 % 16), (float)(r5 % 16), (float)((r2 >> 2) % 24), snap);
			std::uint32_t sx, sy;
			std::memcpy(&sx, &snap.X, 4);
			std::memcpy(&sy, &snap.Y, 4);
			hs.U8(std::uint8_t(type));
			hs.U32(sx);
			hs.U32(sy);
		}
		std::fprintf(f, "csuspend %016llx\n", (unsigned long long)hs.H);

		// Around every tile that is more than plain empty or solid (vines, one-way, destructible, flipped,
		// partly solid): where the rare cases (ties, flips, edges) are
		auto nearPass = [&](const char* label) {
		Fnv64 hn;
		std::int32_t nearCount = 0;
		for (std::int32_t ty = 0; ty < size.Y; ty++) {
			for (std::int32_t tx = 0; tx < size.X; tx++) {
				const LayerTile& tile = _layers[_sprLayerIndex].Layout[ty * size.X + tx];
				if (tile.HasSuspendType == SuspendType::None && tile.Flags == LayerTileFlags::None &&
					tile.DestructType == TileDestructType::None && !IsTilePartiallySolid(tx, ty)) {
					continue;
				}
				nearCount++;
				for (std::int32_t k = 0; k < 6; k++) {
					std::uint32_t r1 = rng.Next(), r2 = rng.Next(), r3 = rng.Next(), r4 = rng.Next(), r5 = rng.Next();
					float x = (float)(tx * 32 + (std::int32_t)(r1 % 48) - 8) + (float)(r2 & 1) * 0.5f;
					float y = (float)(ty * 32 + (std::int32_t)(r3 % 48) - 8) + (float)((r2 >> 1) & 1) * 0.5f;
					Vector2f snap;
					SuspendType type = GetTileSuspendState(x, y, (float)(r4 % 24), (float)(r5 % 16), (float)((r2 >> 2) % 24), snap);
					std::uint32_t sx, sy;
					std::memcpy(&sx, &snap.X, 4);
					std::memcpy(&sy, &snap.Y, 4);
					hn.U8(std::uint8_t(type) | (std::uint8_t(GetTileSuspendState(x, y)) << 4));
					hn.U32(sx);
					hn.U32(sy);
					float bw = (float)(1 + (r4 >> 5) % 40) + (float)((r2 >> 7) & 3) * 0.25f;
					float bh = (float)(1 + (r5 >> 5) % 40) + (float)((r2 >> 9) & 3) * 0.25f;
					TileCollisionParams params = { TileDestructType::None, ((r2 >> 11) & 1) != 0, WeaponType::Blaster, 0, 0.0f, 0 };
					AABBf box(x - bw * 0.5f, y - bh * 0.5f, x + bw * 0.5f, y + bh * 0.5f);
					bool empty = IsTileEmpty(box, params);
					hn.U8((empty ? 1 : 0) | (IsTilePointEmpty((std::int32_t)x, (std::int32_t)y, ((r2 >> 12) & 1) != 0) ? 2 : 0));
				}
			}
		}
		std::fprintf(f, "%s %d %016llx\n", label, nearCount, (unsigned long long)hn.H);
		};
		nearPass("cnear");

		// No shipped level has a vertically flipped sprite-layer tile, so the flipped paths are run on
		// the same level with its tiles flipped in place (the test dump is the last thing this load does
		// before the game would use the map, and the flips are undone after)
		if (_sprLayerIndex != -1) {
			auto& layout = _layers[_sprLayerIndex].Layout;
			auto flipOf = [](std::int32_t i) {
				return ((i & 1) ? LayerTileFlags::FlipX : LayerTileFlags::None) | ((i & 2) ? LayerTileFlags::FlipY : LayerTileFlags::None);
			};
			for (std::int32_t i = 0; i < size.X * size.Y; i++) layout[i].Flags ^= flipOf(i);
			nearPass("cflip");
			for (std::int32_t i = 0; i < size.X * size.Y; i++) layout[i].Flags ^= flipOf(i);
		}

		// Animated tiles and layer auto-scrolling over 2000 updates of varied length, from a fixed seed;
		// the generator, the animations and the layer offsets are put back afterwards
		{
			RandomGenerator savedRandom = Random();
			auto savedAnimated = _animatedTiles;
			SmallVector<Vector2f, 0> savedOffsets;
			for (auto& layer : _layers) {
				savedOffsets.emplace_back(layer.Description.OffsetX, layer.Description.OffsetY);
			}
			Random() = RandomGenerator(0x853c49e6748fea9bULL ^ 7, 0xda3e39cb94b95bdbULL);
			Fnv64 hu;
			for (std::int32_t i = 0; i < 2000; i++) {
				float timeMult = 0.5f + (float)(rng.Next() % 8) * 0.25f;
				OnUpdate(timeMult);
				for (auto& a : _animatedTiles) {
					std::uint32_t fl;
					std::memcpy(&fl, &a.FramesLeft, 4);
					hu.U32((std::uint32_t)a.CurrentTileIdx);
					hu.U32(fl);
					hu.U8(a.Forwards ? 1 : 0);
				}
				for (auto& layer : _layers) {
					std::uint32_t ox, oy;
					std::memcpy(&ox, &layer.Description.OffsetX, 4);
					std::memcpy(&oy, &layer.Description.OffsetY, 4);
					hu.U32(ox);
					hu.U32(oy);
				}
				std::uint64_t st = Random().GetState();
				hu.U32((std::uint32_t)st);
				hu.U32((std::uint32_t)(st >> 32));
			}
			std::fprintf(f, "cupdate %d %016llx\n", (int)_animatedTiles.size(), (unsigned long long)hu.H);
			Random() = savedRandom;
			_animatedTiles = std::move(savedAnimated);
			for (std::size_t i = 0; i < _layers.size(); i++) {
				_layers[i].Description.OffsetX = savedOffsets[i].X;
				_layers[i].Description.OffsetY = savedOffsets[i].Y;
			}
		}
	}
}
