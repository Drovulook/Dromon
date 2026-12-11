# Dromon

A 3D game engine written in Rust, built on top of Vulkan via the `ash` crate.

Dromon is a long-term personal project aimed at learning low-level graphics programming while building a capable and extensible engine. The goal is to eventually power small games with LLM-driven characters.

## Features

### Engine

- Low-level Vulkan renderer using dynamic rendering,
- Directional lighting with shadow mapping,
- Camera system,
- Input handling (keyboard/mouse),
- glTF model loading with textures,
- Custom GPU memory allocator,
- Built-in CPU and GPU profiling, streamed to the CLI over a Unix socket,
- Engine settings in .ron config files.

### Terrain generation and rendering

- precomputed macro world map (oceans and continents with coarse relief, temperature, wind, ocean currents and precipitation)
with png export,
- fine details generated on top of the macro map (SuperSimplex fBm),
- rule-based materials and biomes,
- volumetric terrain with super simplex noise and marching cubes,
- terrain streaming: asynchronous meshing, dynamic LOD, frustum culling,
- terrain texturing with albedo, height, normal and AO,
- oceans with several visual effects (waves, Fresnel reflections, depth-based absorption, shore foam),
- atmospheric fog,
- sun with day/night cycle, sky gradient and stars.

### AI agent sandbox

- `apps/ai_sandbox`: a Claude Code agent drives the running engine through an MCP bridge: camera, time of day, logs and screenshots.
- It edits the app's config and asset sources, which are hot-reloaded, and checks the result in game.
- **Procedural textures** : the agent writes recipes, run as compute shaders to produce terrain textures (albedo, height, normal, AO).
- **Procedural 3D models** : the agent writes density functions, evaluated on a GPU grid and meshed with marching cubes into glTF models.

### CLI

- Companion terminal UI (ratatui) connecting to the engine over a Unix socket.
- Live status: engine state, FPS, build/profiling config.
- Real-time engine logs
- Init call tree, per-frame CPU breakdown, and GPU timestamps.
- Collapsible trees with proportional duration bars.

### Procedural terrain and world map

<p align="center">Coastline with mountains</p>
<p align="center">
  <img src="screenshots/terrain_generation_1.jpg" width="100%" alt="Coastline with mountains">
</p>

<p align="center">Sunset over desert mountains</p>
<p align="center">
  <img src="screenshots/terrain_generation_2.jpg" width="100%" alt="Sunset over desert mountains">
</p>

<p align="center">Macro world map: relief and precipitation; rain shadows create deserts behind mountain ranges</p>
<p align="center">
  <img src="screenshots/precipitation.png" width="60%" alt="Macro world map: relief and precipitation">
</p>

### Procedural 3D models

<p align="center">Models written by the AI agent as Slang density functions</p>
<p align="center">
  <img src="screenshots/3d_objects_from_objgen.jpg" width="100%" alt="Mushrooms, tree stump, branch and rocks generated with objgen">
</p>

### 3D models

<p align="center">glTF models with textures</p>
<p align="center">
  <img src="screenshots/3d_models.jpg" width="100%" alt="3D models">
</p>

### Profiling CLI

<p align="center">Profiling terminal UI</p>
<p align="center">
  <img src="screenshots/cli_profiling.jpg" width="100%" alt="Profiling terminal UI">
</p>

## Status

Active development. The engine foundations are in place; the current work focuses on world generation and rendering.
