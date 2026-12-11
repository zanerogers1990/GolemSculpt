# Golem Sculpt: Renderer Upgrade Plan

The goal is to take the viewport from "good sculpting viewport" to a renderer that makes finished projects look like studio product shots. That means renders good enough for store listings, turntables and client previews, without slowing down sculpting.

This is a hand-off for Claude Code working in this repo. Read **Ground rules** first. Zane will be using the app while you build.

---

## Ground rules: Zane is sculpting while you build

Zane may have `D:\Sculptingapp2\target\release\sculpt.exe` open the whole time. Breaking or blocking his session is not acceptable.

1. **Work only in a worktree.** Create one under `.claude/worktrees/` (for example `renderer`) on its own branch. Never build, edit or check out anything in `D:\Sculptingapp2` itself.
2. **Never touch his build.** Don't write to `D:\Sculptingapp2\target`, don't run `Sculpt.bat`, and never kill or restart a running `sculpt.exe`. The worktree builds into its own `target` folder.
3. **Keep his PC usable.** Build with a job cap (`cargo build --release -j 8`) so compiles don't starve his session. Avoid running the full test suite on loop; run the tests you touched, and the full suite once per phase.
4. **Keep his settings safe.** Any time you launch the dev build, set `SCULPT_SETTINGS_DIR` to a folder inside the worktree (for example `.claude\worktrees\renderer\.dev-settings`). That keeps `%APPDATA%\Sculpt`, his brushes and prefs, untouched. Recovery folders are already per-run and safe.
5. **Use the bridge carefully.** The repo's `.mcp.json` points at `D:\Sculptingapp2\Sculpt-mcp.bat`, which launches his **main** build, so anything checked through it shows the old renderer. To look at the dev build, use a bridge config local to the worktree that runs `Sculpt-mcp.bat` from the worktree. Never change the main `.mcp.json`.
6. **Leave merging to Zane.** Commit on the branch and tell him when a phase is ready. He closes the app before merging.
7. **After a merge, rebuild the main checkout.** `Sculpt.bat` only builds when `sculpt.exe` is missing, so it would keep launching the old exe. Run `cargo build --release` in `D:\Sculptingapp2` once Zane has closed the app.

---

## Where things are now

| Area | File(s) | State |
|---|---|---|
| Frame setup, passes, scene cache | `src/render/mod.rs` | HDR (Rgba16F) forward pass, 4x MSAA, reverse depth. A `scene_key` skips redrawing unchanged frames. |
| Surface shading and finishes | `src/render/sculpt_pbr.wgsl`, `shader.wgsl` | Port of Unity's built-in BRDF (cheap normalised GGX, `pow(1-nv,4)` fresnel). Up to 5 directional lights. Finishes: PBR, lure plastic, metal, clay, wood, glow, matcap. |
| Painted surfaces | `src/render/painted.wgsl`, `paint.rs` | Shares `mesh_surface` / `light_sample` with the above, so shading changes must land in both. |
| Key shadow | `look.rs` (`SHADOW_SIZE = 512`), `key_shadow()` | One 512² map, key light only, 7x7 tent PCF. Cached while lights are frozen. |
| Environment | `src/render/env.rs`, `env.wgsl` | 128² cube, GGX-prefiltered mips, SH ambient from the HDRI. |
| AO / cavity | `post.wgsl` `fs_ssao`, `shader.wgsl` `cavity()` | 8-sample hemisphere SSAO with bilateral blur; screen-space cavity from the normals prepass. |
| Post | `post.rs`, `post.wgsl`, `dof.rs` | Bloom, vignette, Neutral/ACES tonemap, grading, depth of field. |
| Offscreen pictures | `capture.rs`, `render::Side`, `app/recording.rs`, `turntable.rs` | Custom-size targets for loops and timelapses. |
| Perf check | `src/bench_render.rs` | Use it before and after each phase. |

---

## Rules for every change

- **Keep the frame cache honest.** Any new setting that changes the picture goes into `scene_key`. Anything that draws over several frames (accumulation) must restart the moment the key changes.
- **Keep painted and bare surfaces identical.** Shading changes go through the shared functions so `painted.wgsl` picks them up. Test a painted object and a bare one side by side.
- **Leave the matcap path alone.** It's baked lighting and it's what people sculpt with. Nothing in this plan should change how matcaps look or how fast they draw.
- **Don't slow down sculpting.** While a stroke is running, the viewport must be no slower than today (check with `bench_render`). Expensive features run only at rest or in Render mode, or sit behind a quality setting.
- **Old files keep loading.** New `Look` fields need serde defaults so existing scenes and presets open unchanged.
- **Match the house style.** Code comments use the plain-English style already in the repo, and every phase comes with tests like the existing ones.

---

## Phase 1: correct light (small, big payoff)

**1.1 Proper specular response.** Replace the Unity mobile approximation in `physically_shade`:
- Split-sum image-based lighting with a DFG lookup table: a precomputed 2D texture, or Karis's analytic fit if a texture is a hassle.
- Multi-scattering energy compensation (Fdez-Agüera), so rough metals don't go dark.
- Proper Schlick fresnel (`pow5`) and a height-correlated Smith visibility term for direct lights.
- Specular occlusion derived from AO (Lagarde's approximation), so creases stop reflecting the sky.
- *Check:* a sphere sweep of metal and dielectric at roughness 0 to 1 holds brightness across the range. No finish preset should change character, only get more accurate. Compare before/after screenshots of every preset.

**1.2 Shadows.**
- Make `SHADOW_SIZE` a quality setting (512 / 2048 / 4096, default 2048) and fit the light's frustum tightly to the visible objects.
- Replace the fixed tent with PCSS: a blocker search, then a variable-width filter, so shadows sharpen at contact and soften with distance. Add a light-size setting per preset.
- *Check:* no acne or peter-panning on the default test shapes, and the shadow is still cached when lights are frozen.

**1.3 Reflections.** Raise the env cube to 256 (512 as a quality option). For roughness near 0, sample the HDRI directly so chrome and glossy plastic get a sharp reflection.

**1.4 Tone and exposure.**
- Add an exposure control in EV stops.
- Add Khronos PBR Neutral and AgX tonemappers next to the existing ones. Default new scenes to Khronos PBR Neutral, which keeps product colours accurate (important for lure colourways). Existing scenes keep the tonemap they saved.

## Phase 2: refine at rest and a Render mode (the big one)

**2.1 Progressive accumulation when idle.** When `scene_key` is unchanged for a frame, start accumulating instead of just blitting the cached frame:
- Per sample, add sub-pixel camera jitter (Halton), rotated SSAO/shadow noise, a fresh PCSS kernel rotation, and DOF lens samples.
- Add samples into an Rgba32F accumulation buffer and show the running average through the existing post chain.
- Stop at N samples (setting, default 64), then keep showing the result at no cost.
- Any change to the key resets it, so it must never be seen during a stroke or an orbit.
- *Check:* sculpting and orbiting feel identical to today, and stopping converges to a clean, aliasing-free picture in roughly 1 to 2 seconds.

**2.2 Render button.** A still render through the existing `capture` / `Side` path:
- Resolution multiplier 1x to 4x, sample count, transparent background option, PNG out.
- The turntable recorder gets a "samples per frame" option that uses the same accumulation.

**2.3 Ground plane (shadow catcher).**
- An optional floor under the lowest point of the visible objects that receives only the key shadow and contact AO, fading into the background.
- Optional glossy floor reflection: draw the scene mirrored, blurred by a roughness setting.
- It's a Look setting, part of the scene key, and off by default while sculpting.

## Phase 3: studio lighting and materials

**3.1 Rectangle area lights (softboxes).** LTC (linearly transformed cosines) rect lights for the preset rig, with a size per light. This is what produces those long, soft studio highlights on gloss. Keep directional lights as an option.

**3.2 Better AO and contact shadows.**
- Replace SSAO with GTAO (full or half resolution plus denoise), with bent normals feeding the specular occlusion from 1.1.
- Add screen-space contact shadows for all lights: a short depth-buffer march, so fine sculpt detail picks up crisp crease shadows the shadow map can't resolve.

**3.3 Translucent resin finish.** Generalise the lure plastic's back-face thickness trick into a "resin" finish: tint by thickness, light transmission, gloss. Add presets for clear, smoky and coloured resins so Zane can preview prints the way buyers will see them. Optionally add separable screen-space subsurface scattering for wax, clay and skin.

**3.4 Post extras (cheap).** Optional film grain, sharpening, and `.cube` LUT loading for colour grading.

## Phase 4 (optional, later): ray-traced Render mode

A path-traced or hardware-ray-traced (shadows/AO) mode used only for the Render button. wgpu's ray-query support is still experimental, so first check it's exposed on this machine's backend. The CPU BVH (`mesh/bvh.rs`) could be flattened to the GPU as a fallback. Only start this once Phases 1 to 3 are merged and Phase 2's accumulation has proven to be the bottleneck in quality.

**Done (2026-10-18):** a hybrid pass (`render/ray.rs`, `ray.wgsl`). The picture is still drawn by the raster pass. Rays add soft shadows, one bounce of light, reflections and the view through resin. Rays that meet the model see each object as one flat colour (`hit_material`): no paint, no finish patterns, no second bounce.

---

## Phase 5: Path Traced renders (Cycles-grade light, KeyShot-style ease)

Zane asked on 2026-12-09 for "a Cycles-like renderer, or KeyShot". Both are progressive path tracers. Cycles is about correct light, KeyShot about getting a good picture without settings. Phase 5 builds the engine to Cycles' standard and the Render mode around it to KeyShot's ease. It runs only for Render Picture (and later the Render mode below), so sculpting speed doesn't change. It needs a card with ray queries, as Phase 4 does. Other cards keep today's renders.

Work happens on branch `pathtrace` in `.claude/worktrees/pathtrace`, following the ground rules above.

### Stage 1: the path tracer

New files `render/path.rs` and `render/path.wgsl`. Shared files get only call-ins.

- **Every pixel's light is traced, from the camera on.** For each sample, a compute pass traces a ray per pixel from the (jittered) camera. At each surface it meets, it lights the point from every light and bounces on. Up to 8 bounces, with Russian roulette from the second. The result goes where the raster pass's sample went, so refinement (`refine.rs`), bloom, the tone curve and the LUT work unchanged.
- **The surfaces are the finishes themselves.** At a hit the pass builds the same `Surface` that `mesh_surface` builds for a pixel: object-space pattern position, scale, axes, smooth normal, curvature, surface grain. Then it calls `surface_material`, so clay, metal, wood and plastic patterns show in bounces and reflections too. One pipeline per finish (the `FINISH` override), made the first time a finish is rendered.
- **Smooth normals and curvature at hits.** For every object in the picture, the mesh's normals, curvature and faces are copied once per render into shared storage buffers, with a table of where each object starts. A hit reads its triangle's three corners from them. The faces buffer must be the one the acceleration structure was built from, so primitive indices match.
- **One material model.** Diffuse + GGX specular (F0 from metallic), the finish's sheen as a second, sharper lobe, and its scatter as wrapped diffuse. The lobe is picked by estimated Fresnel weight. Light from each light is sampled directly every bounce: softboxes as rectangles, distant lights as discs as wide as their size.
- **Resin is real glass.** Index of refraction 1.5, Fresnel reflect/refract, colour absorbed with distance inside (Beer-Lambert), frost as a rough interface, haze as the chance of scattering diffusely.
- **The world as the look sets it.** A ray that leaves the scene sees the sky's light (`sky_light`, SH or sky/equator/ground) when it left a diffuse bounce, and the surroundings (`environment`, the HDRI) when it left a reflection, so a picture keeps the balance the Look panel set. The camera sees the backdrop, or nothing under Transparent Background.
- **The floor stays a shadow catcher.** The floor shows the backdrop darkened where the model takes light from it (traced lights and sky), with the model's reflection when Reflection is on.
- **Paint.** Painted objects fell back to the Phase 4 hybrid until stage 1b (done 2026-12-10) read the paint composite at hits.
- **Card setting.** Render Picture's "Ray Traced" tick becomes a three-way **Lighting** choice: *Viewport* (the raster render), *Ray Traced* (Phase 4) and *Path Traced* (new, the default on cards with ray queries). There is also `--render-path` for scripted runs, and `path_traced` on the agent's `look` command.
- **Tests.** Shader validated with naga (as `ray.rs` does). A GPU test, ignored by default, renders a lit sphere and checks it converges: brighter facing the key, no NaNs, and the energy of a white furnace scene staying at 1. Times at 1M, 5M and 10M triangles go in `bench_render`.

**Speed pass (2026-12-09), measured.** Oni (clay, 1280x800, 1024 samples, RTX 4090), scored by error against a 16,384-sample render:

| Change | Time | Error | Kept |
|---|---|---|---|
| Stage 1 as first built | 3.96 s | 4.26e-3 | |
| Owen-scrambled Sobol numbers (Burley 2020), dimensions fixed per bounce | same | -8% | yes |
| Highlights past a matte bounce at least alpha 0.3 (Filter Glossy) | same | -16% | yes |
| One light picked per bounce past the first | no faster | +36% | no |
| One pipeline per finish and glow (`PT_FINISH`, `PT_GLOW` overrides): the compiler leaves out the other finishes, so registers drop and more pixels run at once | 3.76 → 1.65 s | identical picture | yes |
| Still renders wait for the sample before last, not the last: the card never idles between samples (fixed cost 0.48 → 0.23 ms per sample) | in the line above | same | yes |
| Russian roulette from bounce 2 (from 3) | 1.65 → 1.50 s | same | yes |
| Russian roulette from bounce 1 | 1.24 s | +5% | no, darker hollows get noisier |
| Workgroups 8x4, 16x8, 16x16, 32x2 | 8x8 is fastest | | 8x8 |

Together: 1.50 s at 3.67e-3, against 3.96 s at 4.26e-3 before, so about 3.5 times sooner to the same noise. Each finish's pipeline takes 0.5-1 s to make the first time it is rendered in a session.

### Stage 1b: paint at hits (done 2026-12-10)

Each painted mesh's paint composite (16 bytes a vertex) is copied into the pool beside its normals, and `ObjectRef.painted` marks an object drawn painted. A picture with paint is traced by a build of the pass made for the scene's palette (`Variant::paint`, a hash of paint.rs's `ModuleKey`): painted.wgsl, its three bindings moved into the pass's own group (10 to 12), paint.rs's generated `eval_slot`, and `pt_painted` (binding 13 the paint). `pt_painted` mixes the hit's three corners' paint as `vs_painted` prepares it, then `paint_from` and `evaluate_surface` run as for a painted pixel, with the Look's finish under the paint set by the `FINISH` override. A painted resin material is shaded opaque (only the Look's own resin is traced as glass).

The pass now reads up to twelve storage buffers. A device with ray tracing asks for up to 16 (every such card has them). A card that cannot give them falls back to Ray Traced, as before. The paint's stand-in buffers must not be the glow table's stand-in, which is written: one buffer bound both read-only and read-write in a pass is refused, and that closes the app.

### Stage 2: denoiser

**Built in first (2026-12-09).** `render/denoise.rs` + `denoise.wgsl`, no download, on the card: a 256-sample render of oni at 1280x800 takes 0.46-0.49 s with it, 0.46-0.47 s without. A **Denoise** tick on the card (on by default, under Path Traced), `--render-no-denoise`, `denoise` on the agent's `render_picture`. The path pass sums, per pixel, the light, its brightness squared, and the first hit's colour, normal and distance (48 bytes a pixel, only while a denoised render runs). At the last sample:

1. Light divided by the surface's colour (patterns stay sharp).
2. Five edge-avoiding a-trous passes, as SVGF steers them: same normal, same distance, a brightness difference within the pixel's noise, the middle's brightness taken from its 3x3 neighbours so a noisy middle cannot pull the weights.
3. A finishing step takes the filtered light only as far as it differs from the pixel's own by what its noise explains. Detail (grain, a highlight's thin line) stands out and is kept. Noise is judged from the 5x5 neighbours on the same surface, never the pixel alone, because a pixel's own variance is high just where its samples came out bright, which darkened pictures. A lone speck, whose own samples disagree four times more than its neighbours', is smoothed away.

Measured on oni (clay, against 16,384 samples): 256 samples denoised 5.36e-3 against 7.66e-3 raw, as clean as 512 raw samples. 64 samples: 8.28e-3 against 10.07e-3. No added darkening (bias -0.4e-3, as raw). Tried and left out: stronger smoothing, lower normal power, no brightness test, which all lost detail. Glass inside a detailed model gains least (what shows through it is not in the guides).

**Intel Open Image Denoise, the better choice (2026-12-09).** Version 2.5.1, Intel's own Windows release (checked against its published SHA-256), loaded at run time from an `oidn` folder beside the exe (`render/oidn.rs`, libloading, no link-time tie); `tools/fetch-oidn.ps1 -Exe <sculpt.exe>` fills the folder (78 MB: its libraries and licences). Where the folder is, the card shows **Best Denoiser (Intel)** under Denoise (on by default); `--render-quick-denoise` and the agent's `intel_denoiser` choose the built-in one. Without the folder, or if it fails, the built-in denoiser's picture is kept and the status line says why.

At the last sample the path pass's sums are read back (48 bytes a pixel). A worker thread averages them into light, first-hit colour and normal and runs OIDN's RT filter (HDR, clean guides, high quality); the card says Denoising. The result goes into the scene picture in place of the average, and bloom, vignette and the tone curve run again before the PNG is written. It runs on CUDA on the RTX 4090 (HIP, SYCL or the processor elsewhere). That adds about 0.2-0.25 s to a 1280x800 render, the library's start included.

Measured on oni (clay, against 16,384 samples):

| | 64 samples | 256 samples |
|---|---|---|
| Raw | 10.07e-3 | 7.66e-3 |
| Built-in | 8.28e-3 | 5.36e-3 |
| Intel | 6.96e-3 | 4.95e-3 |

Raw 1024 samples is 4.26e-3. Clay is the easy case. The difference shows on resin: at 256 samples the built-in denoiser leaves the blue specks of light seen through the resin, and Intel's leaves none. A glass sphere is clean from 64 samples. See-through backgrounds keep their alpha (the denoised colour is written under it).

### Stage 2b: lacquer and brushed metal (for biomechanical pieces)

Zane said on 2026-12-09 that his renders will mostly be biomechanical designs, not people, so the order changed: subsurface (stage 3) moved down, and two material layers came first. Both are Look settings over any finish but resin, under the Surface Grain card (`Look::lacquer`, `lacquer_gloss`, `brushed`, `brushed_way`; `layers` in the look uniform). The viewport, Ray Traced and Path Traced all show them. The path tracer has them exactly; the viewport is close.

- **Lacquer**: a clear coat (index 1.5) on the smooth normal, so it lies flat over grain and grooves. It has its own GGX highlight (Lacquer Gloss) over the finish. The finish under it gets the light the coat lets through, both coming in and going out. In the tracer it is a fourth lobe, picked by its Fresnel weight. In the viewport (`lacquer_over`) it adds a reflection of the surroundings (the traced one under Ray Traced) and one highlight per light, with softboxes widened as `softbox_glint` does.
- **Brushed**: anisotropic GGX. Across the grooves the roughness becomes at least 0.3 (a mirror's highlight smears into a streak), and along them it halves. The grooves run one of three ways:
  - *Follow Shape*: where the surface bends least, from the shape operator of how the normals turn across the triangle in the tracer, or across the pixel in the viewport (`least_bend`). Where the curvature is the same every way, such as a ball or a flat, it falls back to straight.
  - *Straight*: up the object.
  - *Around*: round its upright axis, as a lathe leaves them.
  
  The tracer samples the stretched visible normals (Heitz) in the groove frame. The viewport uses stretched GGX for plain lights, and Filament's bent reflection vector for the surroundings and softboxes.
- Already there before this, so not part of the stage: the rough-metal energy fix (multi-scatter compensation, `energy` from the DFG table) in both the viewport and the tracer.
- Not done: a separate edge colour for metals (F82 tint). Its effect at these sizes is small next to lacquer and brushing.
- Checks: shaders validated by naga (path, ray, raster), the look uniform layout test, and the GPU path test. `--look lacquer=1,lacquergloss=0.95,brushed=1,brushedway=around` for scripted pictures. The agent's `finish` command takes `lacquer`, `lacquer_gloss`, `brushed`, `brushed_way`.

### Stage 2c: glowing parts as lights (built 2026-12-10)

A glow lights what is round it: the Look's Glow layer, or a Glow material painted on part of the model. The floor is lit always (a pool of light under and round the model), surfaces and the fog while a painted glow is a small part of the scene. **Cast Light** (Look, `glow_cast`, 0 to 20, default 1) says how strongly: it multiplies what glows give to surfaces, the fog and the floor, not how the glow itself looks (seen straight, through glass, or in the floor's mirror). Its slider is under Glow in the Material card (curved: 100% a fifth of the way along); over MCP it is `finish` and `finish_adjust` `cast_light`; `--look glowcast=`. At 0 the build is the one without any of this.

- **How it works**:
  - A table of the glowing triangles (`pt_glow`), made once a picture by two passes (`cs_glow_power`: a group per 1024 triangles; `cs_glow_blocks`), and again only when the objects, the paint or the glow settings change. A row of 16 bytes a triangle: its glow seen straight on and from low down (two colours packed as rgb9e5), the light it gives off, and that summed within its block. Then a row a block, and one for all.
  - At a point a few triangles are picked as often as each gives off light, one from each equal share of the whole: 2 for a surface or the fog, 4 for the floor. Those behind the point or facing away drop out before any ray. Of the rest one is taken as often as it would matter there (a reservoir, one random number), and one shadow ray sent to it, inside the lights' own loops (`pt_direct`, `pt_fog_direct`, `pt_floor_dark`).
  - A bounce that meets a glow is weighed against that by the power heuristic (`pt_glow_pdf`), so nothing is counted twice. Through glass the aim has counted it already (`glow_counted`).
  - The floor adds one ray sent up as a matte floor scatters light (`pt_glow_gather`), which finds a glow close over the floor, where aiming does badly. Half of the light comes back (`PT_FLOOR_PALE`). The pool raises the floor's alpha in a transparent picture.
  - Small or not (`pt_glow_small`): the glows count as the area they would cover were they all as bright as the brightest (all their light squared, over the sum of each triangle's light squared over its area), and are small under 5% of all the area. Every pixel reads that from the table's last row.
  - Builds: `Variant::lights` (the table and the floor's pool: the Look's glow with the floor on, or a painted glow) and `Variant::near` (surfaces and the fog aim too: only with a painted glow).
- **What was measured** (oni, 1280 x 720, no denoiser; grain is rmse against a picture of 16384 or 65536 samples; times are seconds for 4096 samples, off and on back to back):
  - A glow all over the model gains nothing from surfaces aiming: Lava Cracks had the same grain (0.32 at 256 samples) for much more time. Lava Cracks, Energy Veins, Bioluminescent and Inner Light all count as not small. So the bounces keep those, and only the floor aims.
  - The floor's pool is light that was not there before. Grain at 256 samples with 1 / 2 / 4 tries: 1.15 / 0.92 / 0.80, for 5.4 / 5.7 / 6.0 s; without the ray sent up 1.63. Lava Cracks on a floor: 3.6 s off, 5.7 s on.
  - Glowing eyes (Glow - Neon painted on both), grain where their light falls, bounces against aiming at equal time (394 samples against 256): Cast Light 4, 4.16 against 3.86; Cast Light 20, 9.45 against 4.39. The same picture in the mean. 2.0 s off, 2.9 s on.
  - The eyes in fog: grain 3.27 off, 2.13 on at 256 samples; 6.1 s off, 9.3 s on. The eyes on a floor: 3.3 s off, 5.7 s on.
  - Working the glow's pattern out at each spot aimed at (`pt_hit_on`, `pt_surface`, the pattern) cost more than everything else: the eyes took 2.0 s by bounces, 6.8 s with the pattern worked out at the spot, 2.9 s from the table.
  - One colour a triangle (the two views' mean) made Neon's cast light 9% too green and 5% too blue, since its colour changes with the view. The two views blended by the cosine at the spot (`pt_glow_seen`) are right to 0.3%.
  - Every place a ray is sent from slows the whole pass, sent or not. With nothing aiming, the build cost 47% more while aiming had its own shadow ray and the floor its own call; 19% with the shadow ray inside the lights' loops.
  - A glow that looks right on screen gives off little light: the eyes light the face faintly at Cast Light 4 and plainly from 10. Hence the range to 20.
- **Known costs**:
  - A painted glow that is not small, with no floor: the build is 20-35% slower than the plain one and aims at nothing. Telling this beforehand needs the paint's coverage on the processor, or the table's verdict read back from the card.
  - A glow of the Look's that happens to be small (Inner Light in two eye sockets) is left to the bounces, but for the floor.
  - 16 bytes a triangle on the card. A table too big for one buffer is not made, and nothing aims.
- **Fixed along the way**: a still render with a moving glow (every preset moves) restarted its samples every frame, so a Path Traced render stopped at about 33 samples whatever was asked. The app's clock is now held at the moment Render was pressed while the samples are drawn (`Running::held_time`).
- `--look glow=<preset>,glowspeed=0` (after the glow, which sets its own speed) holds a glow still, for comparing scripted pictures.

### Stage 2d: fog and light shafts

Zane said "start fog" on 2026-12-09. Fog is a Look setting under Lighting: Fog, Spread, Glow Toward Lights, Fog Colour (`Look::fog`, `fog_spread`, `fog_toward`, `fog_color`; `fog`, `fog_at`, `fog_color` in the look uniform). Only Path Traced renders show it, and the panel says so. The pass has a build with fog and one without (`PT_FOG`), so with fog off nothing changes.

- **The fog**: a Gaussian bell round the middle of the scene, as wide as its half diagonal times Spread, so it has no edge to see.
  - Its density is set so a line through the middle loses 2.0 x Fog² (optical depth). The square gives the slider room at the low end, where haze is: 0.2-0.4 is a haze, 1 is thick.
  - Along a ray, the amount of fog comes out exactly with erf. Where a ray scatters is sampled by inverting it (`pt_fog_flight`, with erfinv), with no ray marching. How much gets through (`pt_fog_through`) is exact too.
- **Lighting it**: where a ray scatters, every light is sampled. The phase is Henyey-Greenstein, with g = Glow Toward Lights, 0.5 by default. A shadow ray finds the model in the way, and that shadow cuts the haze into beams. Softboxes are MIS-weighted against the phase. The ray then goes on in a direction picked by the phase; that pick is the `picked_pdf` a softbox hit is weighed by. Rays that leave see the smoothed sky, as after a matte bounce.
- **The model in fog**: the light reaching surfaces is thinned by the fog on the way (`pt_direct`). The camera sees the model fade into the fog by the free-flight sampling itself.
- **Alpha and the denoiser**: a camera ray that scatters counts as covered (alpha 1). Its guide is the fog colour, facing the camera.
- **Seeing beams**: the model has to stand between the camera and a light. With Dramatic, turning the rig (Light Rotation) about 90 degrees on oni at 25,10 puts the key above and behind, and the horns' shadows cast beams. On spikecraw, the comb of ribs throws striped beams.
- **Speed**: at 512 samples, with the Intel denoiser, oni with fog renders clean in about 1.9 s.
- **Not done**:
  - Glow lighting the fog straight. The glow reaches it only by bounces, so there is no halo round glowing lines; Bloom gives one.
  - A viewport preview of the fog: done 2026-12-11, see "Ground mist and the fog preview" below (no beams in it).
  - Fog low by the floor (height falloff): done 2026-12-11, Mist Height, same section.
- `--look fog=0.35,fogtoward=0.8,fogspread=1,fogcolor=0.95,mistheight=0.4` for scripted pictures. The agent's `environment` command takes `fog`, `fog_spread`, `fog_toward_lights`, `fog_colour`, `mist_height`.

### Stage 2e: dark presets with strip lights

Four lighting presets were added at the end of the list (2026-12-10), so the presets saved in files keep their numbers. Each preset can now shape its own softboxes (`LightingPreset::boxes`, degrees across and up; `None` keeps the shapes from `light_size`). Long thin ones are strip lights: on glossy metal they show as clean lines along the form. The viewport (LTC softboxes), Ray Traced and Path Traced all show them, and the viewport is close to the path tracer.

- **Strip Studio**: tall strips either side, a horizontal strip behind and above, a bar overhead. The ambient is near black.
- **Rim Strips**: two tall strips behind the model, which draw bright edges round a dark form.
- **Neon Strips**: a teal strip on one side and a magenta one on the other.
- **Top Bar**: a long bar above and in front, as in a car studio, which puts a line along every top edge.

Strips show best on smooth metal (smoothness 0.85 or more) or under Lacquer; on rough metal they blur into soft light. The presets set no background: a dark background suits them. The agent's `lighting` command and `--look light=` take the new ids: `strip_studio`, `rim_strips`, `neon_strips`, `top_bar`.

### Stage 2f: depth of field through a lens (2026-12-10)

Depth of field no longer sends Path Traced pictures to Ray Traced. Camera rays start on a lens disc at the eye and pass through the plane in focus (`PathParams.lens`, from `dof::traced_lens`). The lens is sized so the blur far behind the focus matches the viewport's post blur at about 1080 high, for the same Focus Distance and Aperture. An orthographic view sizes it by the orbit distance (`Frame.orbit`, sent as `cam_params.w`; `cam_params.z` carries the sample). The post blur stays off for path-traced pictures.

### Stage 2g: Oil Slick (2026-12-10)

A thin film over any finish but resin, as on oil, heat-blued steel or anodised titanium: Look settings Oil Slick, Film Colour and Swirl, under Brushed. `film_f0` (sculpt_pbr.wgsl) replaces F0 by Airy's two-beam sum through an oxide of index 2.2, at 650, 532 and 450 nm. It is used in the viewport, Ray Traced and Path Traced alike. Film Colour runs 25 to 260 nm as its 1.5th power, so the first-order colours get most of the slider: straw, bronze, purple, blue near 40%, pale blue, then gold, magenta and green. Swirl lets the thickness wander by fbm. `--look oil=,oilcolour=,oilswirl=`; on the agent's material command, `oil_slick`, `oil_colour` and `oil_swirl`.

### Stage 2h: aim the HDRI (2026-12-10)

Loading an HDRI finds its brightest light (`brightest_direction`). It works on a 64x32 grid weighted by solid angle and blurred over 3x3 cells, then takes the brightness-weighted middle of the winning patch. "Brightest Light From" (Left / Front / Right / Back, under HDRI Rotation) turns the picture so that light shines from that side of the current view, keeping its height. It is settled in the next frame, which has the camera (`settle_aim`). `--look hdriaim=`; on the agent's environment command, `hdri_aim`.

### Stage 2i: Stop When Clean (2026-12-10)

A Render card switch, on by default, for Path Traced pictures. With it on, the sample count is the most a picture takes. From 32 samples, and then at every quarter more, a small pass (`NOISE` in path.rs) reads the sums the tracer keeps for the denoiser. It counts the pixels showing something whose standard error of mean brightness, divided by the square root of that mean, is over a limit: 0.1 with a denoiser to come, 0.03 without. Once fewer than 0.5% are over, one more sample is the last, so the built-in denoiser still runs. Measured on Oni under Strip Studio: metal stopped at 191 of 1024 samples (0.67 s against 1.46 s), with error against a 2048-sample render between the 128- and 256-sample levels; clay stopped at 136. Fog is noisy before denoising, so it runs to its full sample count, although it looks clean after the denoiser by about 256. A better test once a denoiser is coming would let such scenes stop sooner. `--render-stop-clean`; on the render command, `stop_when_clean`.

### Stage 2j: Rendered View (2026-12-10)

Stage 4's live path-traced view, built early. A "Rendered View" switch on the bottom bar (shown on a card with ray tracing): while the meshes hold still for two frames, the window's own picture is path traced and refined to the Render card's Samples, up to eight samples a frame inside a 12 ms budget (`live_frame`, `live_more_samples` in app/still.rs; `accumulate_only` in render/mod.rs). A stroke, a drag, an SSphere rig or a tool's preview shows the ordinary viewport, and the count beside the switch says how far it has got. Overlays (wireframe, gizmos) draw over it from a depth-only raster pass. Lit shading only: the finish shows in place of the matcap while it is on. On Oni (2M triangles) at 1920 x 1009 it reaches 64 samples in about 0.2 s and 1024 in 2.4 s. For an agent: `rendered_view` (on, samples, denoise, wait), after which `screenshot` shows the traced picture; `set_options` gained `wireframe` and `show_backfaces`.

### Stage 2k: HDRI Casts Shadows (2026-12-10)

Until now a path-traced picture lit matte surfaces from the HDRI only as a blur (the SH ambient), so a sun or a window in it cast no shadow. Now the HDRI's lights are picked directly: render/envpick.rs builds a pick table from the HDRI's mip that is at most 512 wide (brightness times the row's share of the sphere, with a floor so no direction is left out), kept as an Rg32Float texture (binding 14). path.wgsl picks one direction from it per bounce with MIS against the surface's own sampling (`pt_env_pick`, `pt_env_pdf`, `pt_direct`), on the model, on the floor (four candidates, so an open floor stays unshadowed) and in fog. HDRI Ambient scales the matte part and Reflection the gloss part, as before. A ray that leaves the scene after a bounce reads the HDRI no sharper than the table's mip, so nothing is counted twice. Look panel: "HDRI Casts Shadows" under Light with the HDRI, on by default; `--look hdrishadows=`; on the agent's environment command, `hdri_shadows`. Pictures keep their overall brightness (means within 0.5% on clay, metal and resin; fog 2% brighter); a 256-sample render takes about one and a half times as long with it on, and nothing more with no HDRI.

### Stage 2l: path-traced turntable (2026-12-10)

Stage 4's turntable. The Turntable card has a Path Traced switch (on a card with ray tracing) and a 256-sample choice; a traced loop gets at least 16 samples a picture and the Render card's Denoise (Intel's, run in step with the pictures, where its files are there). The recording shows the time left. 1920 x 1080 at 64 samples with Intel's denoiser took 0.35 s a picture on Oni, so a 360-picture loop takes about two minutes. A matcap is never traced, so the card says so. For an agent: `turntable` (spin, speed, reverse, the loop's size, fps, samples, format, path_traced; it also says how far a recording has got) and `record_turntable` (the same loop settings for that recording alone, path, wait, cancel), which answers when the loop is written or after 100 seconds with how far it has got.

### Stage 2m: picture shape (2026-12-10)

Render Picture has a Shape row: Viewport, 16:9, 1:1, 9:16 (1080 on the short side at 1x, as the loop sizes are). A picture of another shape shows the middle of the view that has that shape (`frame_in`, `framed_fov` in still.rs), and while the card is open the view dims outside that frame. On the render command: `shape`, and `width` with `height` for an exact size in pixels. A render asked for as traced under a matcap no longer says it was traced.

### Stage 2n: shots and camera moves (2026-12-10)

Saved views, kept with the scene (`shots.rs`; slot `shots` of the .sclp, part of the unsaved-work fingerprint). The File panel has two cards under Render Picture. **Shots**: Save This View adds the view (where the camera is, how close, its lens) to a list; a tap on a row glides there; the picked shot can be renamed, set to the view as it is now, moved up and down or deleted (Put It Back undoes the delete); Render All Shots renders every one as the Render Picture card is set, each to its own PNG named for the scene and the shot, and puts the view back afterwards. **Camera Move**: the camera travels through the shots in order (Seconds Between Shots, Pause at Each Shot, Return to the First Shot), Play shows it in the view at its real speed, and Record Camera Move writes it as an MP4 or numbered PNGs with the turntable's recording settings (size, fps, samples, Path Traced), through the turntable's own recorder (`app/recording.rs`: a `LoopRun` with a `Travel`).

The move is a smooth curve through the shots (Catmull-Rom on yaw the short way round, pitch, the pivot, the lens, and the model's size on screen, so a change of lens between two shots reads as a steady push in and not a lurch). Without pauses it eases away from the first shot and into the last and flows through those between; with a pause each leg starts and stops gently; a round trip keeps a steady pace, so the video plays round and round without a hitch. A recorded move frames the middle of the view in the recording's shape, as a picture does, and the view dims outside that frame while the Camera Move card is the one in use (with Render Picture or Shots open too, the frame is that of the card the pointer was on last).

For an agent: `shots` (the list and the move), `save_shot`, `go_to_shot`, `rename_shot`, `move_shot`, `delete_shot`, `render_shots` (all or some, to a folder, with `render_picture`'s settings for that set alone; wait, cancel), `camera_move` (seconds, pause, round_trip, play) and `record_camera_move` (the move's and the recording's settings for that recording alone; path, wait, cancel). Along the way `run` learned to carry a setting called `name` (it used to take the command's place, so `rename_object` and `material_rename` could not be reached through `run`): the command then goes under `command`.

Checked on Oni: three shots rendered path traced at 1080 x 1080 and 48 samples in 1.0 s; a 55-picture traced move with pauses in 2.2 s, the held frames identical and each leg easing in and out; shots and the move's settings come back from a saved file and count as unsaved work; every button of both cards pressed in a test window.

### Stage 2o: Stop When Clean, area by area (2026-12-10)

Stage 2i judged the whole picture at once, so every pixel took samples until the worst part was clean. Now the picture is cut into 16-pixel squares (`AREA` in path.rs) and each is judged on its own. From 64 samples, and then at every quarter more, `NOISE` runs once per area and marks it clean when no more than two of its 256 pixels are over the limit (0.07 with a denoiser to come, 0.02 without: `CLEAN_*` in app/still.rs). The mark is the sample count the area stopped at, kept in a buffer the tracer, the built-in denoiser and the read-back for Intel's all read (`pt_areas`, binding 15). A clean area's pixels leave `cs_path` at once with the average they already hold. The picture is finished when no area is left open (one more sample, so the built-in denoiser still runs) or at the sample count, which is now the most any area takes. The card's progress line says what share of the picture is clean, and the saved line reads "83 samples on average, 64 to 1024 by area".

Two things came with it, because a pass over a mostly clean picture is nearly all overhead (setting a pass going costs 0.1 to 0.25 ms whatever it holds):

- **Accumulate-only samples.** Of a frame's samples only the last is finished with bloom, the tone curve and the copy (`accumulate_only` in `draw_capture`, app/recording.rs); the completing sample is always finished.
- **Bursts.** Several samples in one pass when one is quick: `PT_BURST` in path.wgsl, a build of its own (a looped body made one-sample passes up to 24% slower, so those keep the old build), with the body in `pt_take`. `Pace` in app/still.rs settles how many, 6 to 128, aiming at 8 ms a pass; with Stop When Clean it times the samples from one look at the noise to the next (a look waits for the card, so that time is the samples' own), otherwise frame by frame. A burst never runs past the next look. Each sample of a burst takes the sub-pixel shift its own number has (`pt_jitter`, the same Halton points as refine.rs's `jitter`: the two must agree), so a burst render is the same picture as a one-sample render: on Oni 0.2% of pixels differed, nearly all by one level, and the error against the reference was the same.

Measured on Oni at 1920 x 1080 with 1024 samples asked for, against the build before, each the best of three; the error is RMSE in 8-bit levels against a 16384-sample render, and "worst" is the worst 16-pixel area.

| View | Before | Now |
|---|---|---|
| Close metal, built-in denoiser | 0.39 s, 135 samples, error 1.52, worst 12.8 | 0.47 s, 100 on average, error 1.40, worst 6.9 |
| Whole metal, built-in denoiser | 0.21 s, 115 samples, error 1.38, worst 20.7 | 0.28 s, 83 on average, error 1.10, worst 16.3 |
| Whole clay, built-in denoiser | 0.17 s, 85 samples, error 1.48, worst 27.5 | 0.27 s, 84 on average, error 0.94, worst 12.8 |
| Whole metal in fog, built-in denoiser | 3.97 s, 870 samples, error 1.51, worst 7.4 | 1.69 s, 341 on average, error 2.18, worst 7.3 |
| Close metal, Intel's denoiser | 0.58 s, error 1.22 | 0.61 s, error 1.17 |
| Whole metal in fog, Intel's denoiser | 4.09 s, error 1.13 | 1.83 s, error 1.42 |
| Close metal, no denoiser | 2.94 s, all 1024, error 0.79 | 1.78 s, 374 on average, error 0.92 |
| Whole metal, no denoiser | 1.52 s, all 1024, error 0.53 | 0.64 s, 162 on average, error 0.60 |
| Whole clay, no denoiser | 1.54 s, all 1024, error 0.55 | 0.55 s, 140 on average, error 0.64 |
| Whole metal in fog, no denoiser | 4.63 s, all 1024 | 4.69 s, all 1024 (no area gets clean) |
| Plain 1024 samples, Stop When Clean off | 2.85, 1.43, 1.44, 4.55 s | 2.90, 1.37, 1.38, 4.62 s, the same pictures |

So where the old test already stopped early (a studio view with a denoiser) the new one takes about a tenth of a second longer and is cleaner, most of all in its worst areas. Where the old one ran on (fog, and anything without a denoiser) it is 1.6 to 2.8 times quicker. Fog with a denoiser is the one case that comes out a little grainier than before: the old test took 870 samples everywhere, the new one stops the easy areas at 64 to 100, and the limit was set where the grain in the fog only shows when the picture is blown up (0.10 showed at full size; 0.05 took 2.8 s). A 3840 x 2160 fog picture with the built-in denoiser took 7.2 s. No seams show where areas that stopped at different counts meet, raw or denoised either way. A render that starts again partway (something in the scene changed) opens every area again and starts its looks over.

For an agent: `stop_when_clean` on `render_picture` and `render_shots` as before; `sample_map` on `render_picture` also saves a grey picture of what each area took, as "<name> samples.png" (black few, white all); `look_info`'s `render_picture.progress` gives `samples`, `of` and `clean_share` while a render runs (it can be asked over a second connection); scripted, `--render-sample-map <path>`.

Not done: an area is still judged by the fixed allowance for the denoiser and not by what the denoiser makes of it; Rendered View and the recordings take no areas or bursts (recordings do get the accumulate-only samples).

### Stage 3: subsurface scattering (2026-12-10)

Built: light that goes under the surface, in Path Traced pictures and Rendered View.

- **What it is.** Translucency (Material card, under Oil Slick): how much of a surface's matte light goes under it and comes back out somewhere else. With it Depth (how far the light gets, from a hair's breadth to about an eighth of the model's size) and Inner Colour (the colour that gets deepest: red, green and blue each get as deep as their share of it). Four ready-made materials set the whole look on the plain finish: Skin, Wax, Jade, Marble. It goes on every finish but Metal and Resin (metal lets no light in; resin is glass with a depth of its own). Off by default and in files from before.
- **How it is traced.** A random walk, as Cycles' Random Walk: where a path meets a surface it may go in (as likely as the share of its matte light that does), then flies and scatters inside until it meets the surface from within, losing a little to the material at each scattering. How far a flight goes and how much is lost come from the surface's own colour and the depth (Christensen and Burley's fit, as Cycles has it), so the surface still shows the colour it was given: on a sphere with next to no depth the picture matches the plain one to within a few percent. Where it comes out it is lit as a white matte surface and carries on from there. Pieces pushed into one another count as one body (the walk is out when it has left as many surfaces as it entered). Only surfaces seen directly or in a mirror walk; after a matte bounce a surface is plain matte, which looks the same and is far sooner had. The finishes' own wrapped "light under the surface" (clay, wood, lure) gives way to the walk where Translucency is on.
- **Its build.** `PT_UNDER`, a build of the pass of its own as bursts are, so pictures without Translucency run exactly as before. The walk's way in and first two flights take evenly spread numbers; the rest plain random ones.
- **Cost and grain.** About two and a half times the time of the same picture without it, and grainier at the same samples (the light comes out at a different place for each sample). Close on the Oni at 1920 x 1080 as Skin: 1024 samples 8.2 s (3.3 s without); Stop When Clean with Intel's denoiser 1.6 s (about 100 samples on average), closer to a long reference than 1024 samples with no denoiser; with the built-in denoiser 3.5 s, since under Translucency it waits for a cleaner picture (`CLEAN_UNDER`: its limit halved; it takes less of this grain than Intel's does).
- **The viewport** only hints at it (light a little past the shadow line in the inner colour); the card says so.
- **MCP.** `finish` takes `translucent` (skin, wax, jade, marble), `translucency`, `translucency_depth`, `translucency_colour`; `look_info` reports them, whether they show on the finish in use, and lists the ready-made ones. `--look` takes `translucent=`, `translucency=`, `translucencydepth=`.
- **Not done.** The lure plastic keeps its own thickness trick (Translucency adds to it). Not checked by eye: painted objects with Translucency (their build compiles and runs on the card).

### Stage 2p: a painted glow's reach, told before the first sample (2026-12-11)

Stage 2c left a cost behind. Any picture with a Glow material painted on took the build of the pass that aims at glows from surfaces and the fog (`PT_GLOW_NEAR`), and only on the card, sample by sample, did `pt_glow_small()` find that a glow spread wide is not aimed at. Such a picture ran a fifth to a third slower than with Cast Light at 0, for nothing: in that shader every place a ray is sent from slows the whole pass, reached or not.

Now how far the glows reach is told before the picture's first sample (`render/path/reach.rs`), and the picture takes the build that suits it.

- **How it is told.** The table of glowing triangles is made ahead, by its two passes alone, and its last two rows are read back (32 bytes: all the light, and the two sums the shader's own test reads). `GlowReach::of` is `pt_glow_on` and `pt_glow_small` number for number; a test reads the constants out of path.wgsl so the two cannot drift apart. The table's passes depend on the palette, the finish and the Look's glow and on nothing else of a build (a test walks their calls in naga and holds them to that), so they are made on their own, and `ready` takes the same pair for the build.
- **What it picks.** `none` (a Glow material in the palette, nothing of it lit in the picture): the build without aiming. `small` (eyes, runes): the build that aims, exactly as before. `wide`: without a floor the build without aiming, the very one Cast Light 0 takes; with a floor the one whose floor alone aims (`PT_GLOW_LIGHTS` without `PT_GLOW_NEAR`), so the pool of light under the model stays.
- **When.** Once each time the table has to be made again (the objects, the paint, the palette or the glow's settings changed: the table's own key), never while samples add up; the answer is kept with the tracer from picture to picture. It waits for the card: 3 to 13 ms on the Oni (2.1 million triangles painted), 21 ms the first time. `trace` then finds the table made and does not make it twice.
- **The picture is the same.** In the aiming build the shader's own test had switched the aiming off for a wide glow; the other builds are that build with the unreached code left out. Nothing starts again when the build changes: the build is no part of what a picture is (`scene_key`).
- **Rendered View does not hitch.** Making a build takes seconds, and the view stands still meanwhile. So the view never has a build made that it would not have had before: while the one wanted is not made and the one that aims is, that one goes on drawing (`Path::build_for`), the same picture only slower, until a render has made the other. A render always takes the build wanted. The first sample after the reach is told goes alone, by the build for bursts where the render uses them (told to take one sample), so no build is made for that one sample. Painting with Rendered View on: after each of three wide strokes the view was at 256 samples again in 0.3 to 0.5 s, and showed the new paint.
- **MCP.** `finish` and `look_info` report `finish.glow.painted`: `"small"`, `"wide"`, `"none"`, or null when the last path-traced picture had no painted glow that casts light; `painted_check_ms` is how long the telling took.

Measured on the Oni at 1280 x 720, 8192 samples, no denoiser and no Stop When Clean, in seconds; Cast Light 0 and 1 by turns, three of each back to back, the middle one given. "Before" is the commit this started from.

| Picture | Before, Cast Light 0 | Before, Cast Light 1 | Now, Cast Light 0 | Now, Cast Light 1 |
|---|---|---|---|---|
| Wide painted glow (the upper head), no floor | 3.85 | 4.57 (19% slower) | 3.84 | 3.84 (the same) |
| Wide painted glow, floor | 6.74 | 11.63 | 6.85 | 10.86 (7% quicker than before) |
| Small painted glow (the eyes), no floor | 4.09 | 6.76 | 3.81 | 6.30 |
| Small painted glow, floor | 7.35 | 12.22 | 6.62 | 12.00 |

The small glow's rows are the same build before and now; they were timed in separate sittings, and what differs is the machine's swing. With Cast Light at 0, or no Glow material in the palette, nothing here runs. The pictures against the ones before, as RMS in 8-bit levels at 8192 samples: wide without a floor 0.015 (two runs of one build differ by 0.014); wide with a floor 0.25, where one such picture's own grain is 0.29 (the build without aiming draws its random numbers in another order: another sample set, not another picture; the worst 16-pixel area's average moved 0.08 of a level); small 0.04 without a floor and 0.11 with. No pixel differed by more than 3 levels.

Not done: builds are still made on the interface thread, so the view goes over to the quicker build only once a render has made it; made on a worker, it could go over by itself. The Look's own glow is as it was (it is always spread, and aims only from the floor). Later the same day: the table's passes bound what the scene's rays meet though they send none, and in the first frame after a scene opened that was not yet built, so the card refused the table once (a warning in the log) and that one picture took the aiming build. They now bind an empty one of their own.

### Stage 2q: Stop When Clean and the picture the denoiser gives (2026-12-11)

Stages 2i and 2o left this open: an area is judged by a fixed allowance for the denoiser and not by what the denoiser makes of it, and fog and Translucency were thought to stop late for that. It was measured before anything was built, and the answer is narrower than expected.

**What was measured.** Oni at 1280 x 720 in nine set-ups (the table below), each with both denoisers: a 16,384-sample denoised picture as the reference, Stop When Clean pictures with a cap of 4096, and pictures of a fixed 64, 100, 156, 243, 378 and 590 samples. Error is the RMS difference from the reference in 8-bit levels, over the whole picture and over each 16-pixel area.

**What it showed.** With the built-in denoiser the rule was not late. The error of the finished picture falls with the samples nearly as the grain does (Jade, whole picture: 3.00 at 64 samples, 2.10 at 156, 1.46 at 378, 1.21 at 590), so an area given fewer samples comes out measurably worse: the filter averages grain, it does not make detail. Letting each area stop at the first of the fixed counts that leaves it within a quarter of a level of what the rule leaves it (a judge that knows the reference; it cannot see past 590 samples) would have taken fog from 353 samples on average to 297, Jade from 719 to 710, Skin from 331 to 313. The halved allowance for Translucency (`CLEAN_UNDER`, stage 2o) is what makes Jade take 719 samples where Intel's takes 338, and it buys what it costs: 0.74 against 0.93. With Intel's denoiser the same judge finds one thing: fog, 353 samples to 125. Its picture of open fog hardly changes after the first hundred samples (areas the rule gave 200 to 600 samples: 1.25 levels out at 64 samples, 0.89 at the 452 they took). Jade 339 to 301, Skin 124 to 108, clay 114 to 98: nothing worth a rule.

**What was built** (`render/path/settle.rs`, `CLEAN_CALM` and the constants beside it in `app/still.rs`). For a picture bound for Intel's denoiser, each look at the noise also runs the built-in filter over the picture as it stands (`Denoiser::filter`, its passes without the last step) and compares the result with the one kept from the look before. How far it moved while the samples grew by a quarter says how far it is from where it settles (a move of `m` between `n0` and `n` samples: `m` squared over `1/n0 - 1/n` for one sample, over `n` for the picture), measured as the grain is, against the square root of the brightness, with the worst 4-pixel square of an area standing for it. An area is clean when its grain is within the allowance, as before; or when it is plain (what the camera's rays first met there is one flat face of one colour, or nothing: open fog before the backdrop, a bare floor), its denoised picture has been compared three times and is within 0.03 of settled, and all but the usual few of its pixels are within twice the allowance for grain (so never fewer than a quarter of the samples it took before). Nothing can take more samples than it did. The built-in filter stands in for Intel's because Intel's takes about a tenth of a second longer than it for a picture this size (clay: 0.55 s against 0.42), more at every look than the looks could save.

With the built-in denoiser, and with Denoise off, the rule is as it was: the same code runs. (An average that differs by one sample between the columns below differed so from run to run before: how many samples a pass holds goes by the clock.)

**Old rule against new** (Stop When Clean, cap 4096; the seconds are from two sittings on a machine other sessions were using, and swing by a fifth; the back-to-back timing is below):

| Scene | Denoiser | Samples: old, new (average; all 64 to 4096 by area but where said) | Seconds: old, new | Error, whole picture: old, new | 99th area of 100: old, new | Worst area: old, new |
|---|---|---|---|---|---|---|
| Clay | Intel's | 114, 114 | 0.55, 0.66 | 0.78, 0.78 | 2.37, 2.37 | 3.32, 3.32 |
| Clay | built-in | 114, 114 | 0.42, 0.50 | 0.82, 0.82 | 2.54, 2.54 | 4.91, 4.91 |
| Metal (Antique Gold) | Intel's | 116, 116 | 0.56, 0.79 | 1.10, 1.10 | 3.46, 3.45 | 4.54, 4.54 |
| Metal (Antique Gold) | built-in | 116, 116 | 0.44, 0.51 | 1.16, 1.16 | 3.46, 3.45 | 4.79, 4.79 |
| Resin (Emerald) | Intel's | 624, 624 | 5.51, 5.38 | 4.41, 4.41 | 18.96, 19.31 | 44.30, 44.30 |
| Resin (Emerald) | built-in | 624, 624 | 5.07, 5.59 | 5.03, 5.02 | 20.94, 20.77 | 43.37, 43.37 |
| Fog with light shafts | Intel's | 352, 246 | 1.18, 1.17 | 0.98, 0.99 | 2.78, 2.79 | 5.17, 6.41 |
| Fog with light shafts | built-in | 352, 352 | 1.09, 1.24 | 1.80, 1.80 | 4.01, 4.01 | 6.02, 6.02 |
| Fog before a backdrop full of detail | Intel's | 185, 173 | 1.46, 1.29 | 0.98, 0.99 | 2.49, 2.49 | 6.07, 6.70 |
| Fog before a backdrop full of detail | built-in | 184, 185 | 1.30, 1.22 | 1.45, 1.45 | 3.25, 3.25 | 5.09, 5.09 |
| Translucency: Jade | Intel's | 338, 338 | 2.47, 2.57 | 0.93, 0.93 | 2.84, 2.84 | 4.76, 4.76 |
| Translucency: Jade | built-in | 719, 719 | 4.57, 4.69 | 0.74, 0.74 | 2.23, 2.23 | 5.82, 5.81 |
| Translucency: Skin | Intel's | 124, 124 (64 to 3508) | 1.42, 1.48 | 1.10, 1.10 | 3.26, 3.27 | 4.39, 4.40 |
| Translucency: Skin | built-in | 330, 331 | 2.86, 3.16 | 0.88, 0.88 | 2.57, 2.58 | 3.49, 3.49 |
| Small painted glow, floor, moody | Intel's | 81, 81 | 0.79, 0.86 | 0.97, 0.97 | 3.63, 3.62 | 5.30, 5.28 |
| Small painted glow, floor, moody | built-in | 81, 81 | 0.64, 0.67 | 1.17, 1.17 | 4.23, 4.23 | 6.55, 6.55 |
| Moody (charcoal clay) | Intel's | 84, 84 | 0.47, 0.53 | 0.87, 0.87 | 3.55, 3.55 | 5.93, 5.93 |
| Moody (charcoal clay) | built-in | 84, 84 | 0.35, 0.37 | 0.88, 0.88 | 3.45, 3.45 | 6.90, 6.90 |

Timed back to back with Intel's denoiser, unchanged build, new, unchanged, new, four renders each, medians in seconds: fog 1.19, 1.07, 1.18, 1.08 (a tenth quicker for 30% fewer samples: most of such a render's time is the handful of areas that run to the cap, which nothing here touches); fog before the detailed backdrop 1.31, 1.25, 1.31 (the fourth sitting was disturbed: 1.37 then three at 2.10); clay 0.52, 0.53, 0.52, 0.52.

In the fog picture 36% of the areas stopped earlier; their error went from 0.37 to 0.42 of a level on average, and the worst of them from 0.70 to 0.91. The areas whose number rose most (the fog straight above the head, 4.9 to 6.4 levels at a brightness of 180) took all 4096 samples under both rules: Intel's filter reads its neighbours, which are now a little grainier. In the other scenes a handful of areas stop earlier (0.1 to 0.3% of the 3600: a floor's reflection, a flat patch of the model); the most any of them lost is 0.9 of a level (Emerald resin, a dark area under the head, 3.66 to 4.56).

**What the looks cost.** A look was about a hundredth of a second before (most of it waiting for the card to finish the samples sent ahead) and is the same now within what can be measured: over the nine scenes a picture's 19 looks took 107 to 268 ms in all under the old rule and 98 to 242 ms under the new, and for the Intel-bound pictures, the only ones whose looks changed, 107 to 261 ms before and 125 to 233 ms now. What the filter's passes add is lost in the swing from sitting to sitting; clay, where nothing else changed, renders in the same 0.52 s. `render_picture`'s answer now ends with how many looks there were and how long they took in all.

**What was seen**, zoomed in four or five times, reference, old and new side by side: the fog above the head (the area with the largest rise) is a smooth gradient in all three, and old and new cannot be told apart; the white and dark lines of the backdrop behind the fog are as sharp in the new picture as in the old, in an area that went from 477 samples to 128; the dark floor under the fog, brightened twice over, shows the same faint unevenness in old and new (a quarter of a level between areas in both); Jade's reflection in the floor, brightened four times, is the same but for a few specks at the bottom edge.

**Tried and left out.**

- The same rule for every area and both denoisers, at three settings of how settled is settled enough (0.02, 0.03 and 0.04 for the built-in filter; half as much again for Intel's). Samples on average, then error of the whole picture, old rule first: fog with Intel's 352, 186, 128, 110 and 0.98, 1.07, 1.19, 1.26; fog with the built-in 352, 292, 186, 139 and 1.80, 1.89, 2.20, 2.45; Jade with the built-in 719, 631, 401, 266 and 0.74, 0.77, 0.99, 1.28; Skin with the built-in 330, 328, 254, 163 and 0.88, 0.88, 0.98, 1.23; Emerald resin with Intel's 624, 618, 571, 486 and 4.41, 4.42, 4.78, 5.31. Every sample saved is paid for in error, at about the rate a looser allowance for grain would charge. The measure itself is the weak part: where the filter reaches wide, an area's denoised light moves as one, so a look gives one number per area and three looks do not make a steady estimate. With the built-in denoiser, even kept to plain areas, dark patches of floor in the fog closed at 101 samples that the old rule gave 477, and came out 3.7 levels wrong where they had been 1.6. Intel's does not mind: the same early areas come out within a level under it.
- Plain areas given a looser allowance without the comparing (Intel's; two, three and four times the allowance): fog 352 to 221, 212 and 211, as much as with it; but at three times a floor reflecting Emerald resin closed early too and one area went from 4.2 levels to 9.2 (13.1 at four times). The comparing is what keeps a reflection open, and twice the allowance is where the rule now stops trusting it.

Not done: the built-in filter can say how unsure its own result is (it carries a variance through its passes), which would be a steadier judge than comparing looks; as it stands that number is far too small where the filter reaches wide (the passes' taps overlap and it treats them as apart), and nothing above suggests the built-in denoiser has samples to give back. Recordings and Rendered View are as they were: neither uses Stop When Clean's looks. A real HDRI behind fog was not tried (none is in the repository); the backdrop in the table is a picture of lines and discs made for the purpose. The tooltip's new last sentence is in English only.

### Stage 4: KeyShot-style Render mode

- **Live path-traced view:** done, Stage 2j.
- **Lighting studio presets:** one-click studio set-ups (softbox key + rim, product white, dark dramatic, outdoor HDRI), each a Look preset.
- **Lens:** thin-lens depth of field in the path tracer (focus by clicking the model), replacing the post-effect blur for path-traced pictures.
- **Turntable:** done, Stage 2l.

### Ground mist and the fog preview (2026-12-11)

Two of Stage 2d's "not done": fog that lies low by the floor, and seeing the fog in the ordinary viewport while it is set up.

**Mist Height** (Look, Lighting, under Fog Spread; `Look::fog_height`, default 1, serde default so old files and presets are unchanged). At the top the slider reads "Whole Scene" and the fog is Stage 2d's bell, traced by the same build as before. Lower, the bell also thins out going up from the mist's level, the bottom of the scene (where the floor is; with the floor off the mist lies there too). Below that level it stays as thick as at the level, so a ray past the floor's faded edge, or under a floating model with no floor, goes on through mist rather than into an ever-thicker wall.

- **The density**: bell x exp(-k (height - level)) above the level, the bell alone below. k = 30 (1 - Mist Height)^2 / the scene's height (at least a quarter of its half diagonal): at 0 it thins by e in a thirtieth of the scene's height, and it eases off toward the top so the last steps up to Whole Scene change little (`look::mist_rate`). The level and k travel in the two spare slots of the look uniform (`fog_color.w`, `fog_at.w`), set only with a mist.
- **Some of the fog that sinks gathers in the mist** (`mist_gathered`, `MIST_GATHER` 0.5): the density is multiplied by the square root of (the fog in a line straight up through the middle with no mist, over that with it). With 0 the mist was the bottom of the bell only and too thin to read; with 1 (all of it) a low mist is a white wall. So Fog keeps meaning "how much fog" as the mist lowers.
- **Exact along any line** (render/fog.wgsl): a Gaussian times a falling exponential is a Gaussian with its middle moved, so in each part of a line (above and below the level, split where it crosses) the fog met is erf differences, and where a ray scatters is that turned round, with no stepping. A low mist puts the moved middle far off the line, where erf is 1 in single precision, so the sums are done with the logarithm of erfc (Numerical Recipes' erfcc, good to 1.2e-7 of erfc however far out) and its inverse (Giles' erfinv as a first guess, erfc's tail far out, two Newton steps on the logarithm).
- **One density everywhere**: everything that uses it goes through `pt_fog_through` and `pt_fog_flight` (how much light gets through, where a ray scatters; `pt_fog_direct`'s shadow rays and the glow aiming's dimming both call `pt_fog_through`), and under the build constant `PT_MIST` (`Variant::mist`) those two call fog.wgsl's `fog_depth` and `fog_flight`. Without a mist the build is the old one, line for line.
- **Twin and tests** (render/fog.rs, the same sums on the processor): against the fog added up in 200,000 steps in double precision, for lines level at four heights (and against the closed form for a level line: the bell's own times exp(-k (h - level))), straight down to and past the floor, slanted, and k from 0 to 60; where a ray scatters meets the fog it should to 0.2%; erfc's logarithm against erfc added up, its inverse back to x out to x = 80; a mist with k = 400 stays finite. `look.rs` checks Whole Scene leaves the uniform as before and a lowered mist sits at the bottom of the scene.

**Checked** (oni, Dramatic, Light Rotation 90 so the key is behind and above, 960 x 540, pictures in `D:\Sculptingapp2\target\w\fog\out\`):

- Whole Scene against the build before (`render-batch` 05a0ebf), Fog 0.4, 256 samples, no denoiser: mean difference 0.0009-0.0018 of an 8-bit level, largest 5, 0.25-0.5% of pixels; two renders of the old build differ from each other by as much (0.0018, largest 8). 0.27-0.28 s against 0.28-0.29 s.
- Low mist (`b-mist35.png`, `b-mist15.png`, Fog 0.6, Mist Height 35% and 15%, camera low at pitch 3): thick at the floor and thinning smoothly up, no band where it ends, the mask's shadow cut out of the lit mist under it, the head clear. `d-mist35-side.png` with the key from the side, `d-mist35-nofloor.png` with the floor off (a sea of mist under the floating mask). The face above the mist comes out 10% (15%) to 30% (35%) brighter than with no fog (`b-nofog.png`): light the lit mist sends back up, and some haze; the top of the horns is unchanged.
- Rendered View shows the mist (`19-screenshot.png`).

**The fog preview in the viewport** (render/fog.rs `FogView`, fog_view.wgsl). One pass over the drawn scene, after the viewport pass and before the post effects, while the Look has fog and the shading is lit: each pixel is dimmed by the fog between the eye and what its depth says it shows (the model, the floor met as the tracer meets it, fading at its edge, or the background far off; the four depth samples of an outline each counted), and the light the fog sends toward the eye is laid over it, premultiplied. That light is the sky's average (`pt_sky` all round) plus each light through Henyey and Greenstein's phase: a distant light as colour x pi, a softbox as its radiance x area x how far its face turns to the point / distance^2 (as the tracer's `pt_softbox_*`), at the point halfway into the fog seen, each dimmed once a frame on the processor by the fog between the fog's middle and the light. It uses the same amounts as the tracer (fog.wgsl), so Mist Height shows the same. Each refining sample gets it before it is folded in.

- **Off is off**: with Fog at 0, or under the matcap (baked lighting, for sculpting), the pass is not drawn and its pipeline never made. `--render-shots` from this build and the one before: 120 pictures, largest difference 0. `--bench-render-ab` against the one before, 1M and 5M triangles, best of 3: every cell within the machine's swing either way (0.58x to 1.26x both ways in single cells, while other work was running; nothing new runs with no fog).
- **Its cost**: a `lit fog` row in `--bench-render` (Fog 0.5, Mist Height 0.4). Back to back in the same run it was within the noise of `lit` (1M: 2.05 / 2.04 ms against 2.86 / 3.04; 5M: 5.60 / 4.98 against 4.78 / 5.02 for orbiting frames, the machine busy). It runs in every frame with fog, strokes included: dropping it while the picture moves would make the fog flash off and on with every stroke and orbit.
- **The frame cache**: the preview reads only the look uniform, the camera and the depth, all already in `scene_key`.
- **Painted and bare** get the same fog (it works on the finished pixels, not in the surface shaders): `d-painted-view.png`, a painted forehead.
- **Against the Path Traced picture** (same settings, 960 x 540, preview pictures by Render Picture with Viewport lighting): `b-whole60.png` / `b-whole60-view.png` (Fog 0.6, Whole Scene), `b-mist35*.png` (Mist Height 35%), `b-mist15*.png` (15%), `d-mist35-side*.png` (key from the side). The fog itself agrees to a few levels in 8 bits: the background top-left 52 traced against 51 previewed (Whole Scene), the misty floor 50 against 50 (35%) and 55 against 55 (15%); the bright halo round a light behind the model matches. What differs: no beams or shadows in the preview (the mask's shadow in the mist, the dark under it, the light cut by the horns), so fog in the model's shadow comes out brighter; no light that scatters more than once, so thick fog is a little less coloured than traced; the haze over the lower model is a little stronger (the chin goes into the mist more). The model itself is brighter in the viewport than traced under Dramatic, with or without fog: that is the viewport's lighting, not the fog.
- **Plain Render Picture and recordings** (Viewport lighting, and Ray Traced) now have the fog as the window shows it, the preview's pass being part of the raster picture they are made from (checked on still pictures; a recording was not made); Path Traced pictures, recordings and Rendered View trace it in full.

**MCP**: `environment` takes `mist_height` (0 to 1; outside that it is brought in and the notes say so: "mist_height goes from 0 to 1: 2 was taken as 1."; not a number: refused by the catalogue, "mist_height should be a number."), and reports `fog.mist_height`, `fog.fills_whole_scene` and `fog.shows` (where the fog is seen). `--look mistheight=`. Checked live in a test copy.

**Not done**: beams in the preview (the key's shadow map could give them by marching along the ray at rest); multiple scattering in the preview; the tooltips are in English only (the neighbouring fog tooltips are not translated either).

### My Lights: lights you place yourself (2026-12-11)

The Lighting card has two buttons at its top: **Presets** and **My Lights**. My Lights starts as the lights the preset has at that moment (where they stand as the view is, their colours, strengths, softbox shapes with Light Size worked in), so nothing jumps, and from then on they are the user's: up to eight (`lights::MOST`; the card says "Eight lights is the most. Remove one to add another." and greys Add Light out). Presets goes back to the preset and keeps the user's lights for next time. Start Again From <preset> (asks for a second click) replaces them with the preset's.

- **A light** (`look/lights.rs`, `OwnLight`): a name, on or off, Brightness (0 to 5, 1 about a key), Colour, Size (0.1 to 150 degrees as seen from the model: small is a bare bulb, crisp shadows and tight highlights; big is a softbox, soft shadows; the same amount of light either way), Shape (Square, Tall Strip, Wide Strip: a strip is an eighth as wide), and where it stands as two angles, Around (0 in front, 90 to the right, 180 behind) and Height (90 overhead).
- **Moving one without numbers** (`ui/lights.rs`, `app/lights.rs`):
  - Each light is a dot in the view on a ring round the middle of the picture. The ring stands for a ball round the model; a dot's place on the ball is where its light stands, a filled dot on the near half, a hollow one on the far half. A dot is dragged to move its light, and dragged out past the ring's edge the light goes on round behind the model (as far past the edge as the pen is, the dot comes back inside: `on_ball`). A tap picks the light. A light that is off has its dot struck through.
  - **Light This Spot**: then a click on the model, and the light stands where it shines straight onto that spot (along the surface's normal). **Put Shine Here**: then a click, and it stands where its highlight shows on that spot as the model is seen now (the view mirrored in the surface). A softbox is near, so it is stood where the line from the spot meets the ball the softboxes stand on (`seen_along`), not just turned to that direction.
  - The Around and Height sliders do the same by numbers.
- **When the dots show**: only while the Lighting card is open on My Lights; not with a matcap on, not in the clean view. A stroke on the model puts them away (they are in the brush's way otherwise) and the pointer back over the card's rows brings them back. They are the interface's, drawn over the picture like the panels, so they are in no Render Picture, turntable, timelapse or Rendered View output, and the bridge's `screenshot` leaves them out unless it is given `light_dots: true`.
- **All the lights together**: Brightness and Rotation are the same sliders the presets have and turn or dim the user's lights too. **Follow Camera** is the user's lights' own switch and starts off: the lights stay where they were put round the model while the view turns (what a person placing lights expects, and what a turntable then shows is the model turning in fixed light). On, they turn with the view. Switching it moves nothing at that moment (`set_own_follow` works the angles out again in the other axes). **Light From Around** (0 to 2) scales the preset's sky, horizon and ground light and, up to 1, what the model reflects of them: 0 is a dark room with only the user's lights. With an HDRI on it is greyed out, since the HDRI lights from around then and has its own sliders. Shadows, Softbox Lights and Shadow Detail are as for presets. The preset's Light Size slider is not shown: each light has its own Size.
- **Every draw mode gets them the same way**: `Look::uniform` fills the uniform for the preset and, when My Lights is on, `own_uniform` writes the user's lights over the preset's in the same arrays (`light_dir`, `light_color`, `light_pos`, `light_side`, `light_up`), now eight long (`MAX_LIGHTS`). Lights that are off or dark are left out, so they cost nothing. So the plain viewport, Rendered View, and Render Picture plain, ray traced and path traced all read the same lights, and the frame cache's key (which holds the whole uniform) changes with them.
  - A light far away (Softbox Lights off) now has its own size: `light_dir[i].w` is the tangent of half the angle it covers, read by `light_toward` (ray.wgsl) and `pt_distant_toward` (path.wgsl) where they read the key's size for every light before. For a preset every light's w is the key's, so presets are as they were.
  - The path tracer's loops (`pt_direct`, `pt_floor_dark`, `pt_fog_direct`, the resin glint) already run to `light_count()`, so the user's lights reach surfaces, the floor and the fog with no new code and no new place a ray is sent from.
  - The ray traced pass keeps how much of each light reaches a pixel in an 8-bit picture, one channel a light, the fifth in another picture's alpha. With more than five lights two lights share a channel (`ray_reach_pair`, `ray_reach`: each is 0, a half or 1, so the pair is a number from 0 to 8, read back exactly because the picture is read by texel). With five or fewer nothing changes.
  - The plain viewport has one shadow map, so one light casts the soft shadow there: the first light, or the one ticked **Casts the Viewport's Shadow** (`OwnLights::shadow`; if that one is off, the first that is on). It goes first in the arrays, where the shadow map's light always was. Every light still has its contact shadow there (`Surface::contact_more` for the sixth to eighth). Rendered View and ray traced or path traced pictures draw every light's shadow. The tooltips say so.
- **Saved** with the scene in the Look (`Look::own`, serde default: a scene from before opens on its preset, exactly as it was).
- **Undo** (added 2026-12-11; `app/lights/undo.rs`, `look/lights/lighting.rs`, `history/lights.rs`): every change to the user's lights is one step of the app's own undo, in one history with the strokes: Ctrl+Z, the Undo and Redo buttons, the History list and the bridge's `undo` and `redo` take them in the order they were made, each by its own kind. The other Look settings still have no undo.
  - **What a step is**: a drag of a dot or of a slider (Brightness, Size, Around, Height, the colour picker, and under All the Lights: Brightness, Rotation, Light From Around) from press to release; a name typed, when the box is left; each button (Add Light, Copy, Remove, Put Back, On/Off, a Shape, Casts the Viewport's Shadow, Follow Camera, Shadows, Softbox Lights, Start Again From); each click on the model that Light This Spot or Put Shine Here waited for; Presets and My Lights at the top of the card, when that changes what lights the model; and each command of the bridge that changes the lights. A drag that ends where it began, a double tap on a slider (which opens its box to type in) and a dot only held are no step.
  - **What they are called** in the History list and the toast (`Lighting::change`): Move Light, Light Brightness, Light Colour, Light Size, Light Shape, Switch Light On, Switch Light Off, Rename Light, Add Light, Copy Light, Remove Light, Put Back Light, Use My Lights, Use Preset Lights, Start Again From <preset>, Lights Follow Camera, Light From Around, Viewport Shadow, Lights Brightness, Lights Rotation, Shadows, Softbox Lights; Change Light when one command changed several things of one light, Change Lights for anything else.
  - **How a step is made**: nothing that changes the lights records anything. A watch (`Running::lights_watch`) looks at them once a frame, after the interface has run, and keeps the lighting as the last step left it (`Lighting`: the user's lights as the file keeps them, the light Put Back would bring back, and what is set for all the lights). When the lights differ from that and no button of the pointer is down, the difference becomes a step that keeps the lighting from before (`History::push_lights`). A change of numbers alone waits 0.35 s after it is let go, because the first tap of a double tap on a slider moves it and the second puts it back; anything else that begins meanwhile (a press elsewhere, a command, a call of the bridge, another scene opened) makes it a step at once, so the steps stand in the order things were done. So a new control on the card, or a new command, is undone without knowing about undo. The sky's settings, when they come, are one more field of `Lighting` and a line each in `of`, `put`, `same_own` and `is`.
  - **Undo and Redo** change the step's lighting and the look's for each other (`History::step_lights`, `Lighting::swap`): the lights come back to the last bit, so the uniform is the same and the viewport, Rendered View and a rendered picture are the same to the pixel (the frame cache's key holds the uniform, so the view starts again at once). The card shows the light that came back, never one that is gone, and a click that was waited for is no longer. It does not need the card: it works with the card closed and with the presets lighting the model. While a dot or a slider is still held, Ctrl+Z waits, as it does during a stroke.
  - **In the history** a step of the lights is `Edit::Lights`, with routines of its own; the routines of the model's steps never see one, and none of them was changed. It keeps a few hundred bytes and no mesh, and the caps count it exactly as they count a small stroke in its place (the same steps are let go at the same moments and the user is told the same: tested over the cap tests' own cases). It is **not an edit of the model**: `History::edits` does not move, so a Remesh at work in the background is not thrown away; the scene is not marked unsaved and no recovery copy is written for it, as none was before (changing only the look never was unsaved work; `History::model_steps`, which the mark of the scene now reads, counts the model's steps alone and is not moved by anything done to the lights); and the timelapse gets no cue.
  - **What is set for all the lights** (Brightness, Rotation, Shadows, Softbox Lights) belongs to the preset too. A step keeps it only when it was changed while My Lights lit the model; under Presets those four have no undo, as before.
  - **Sun & Sky** (added when the two were brought together, 2026-12-11): its own settings (`Look::sky`: on, Time of Day, Sun Direction, Haze, Show the Sky Behind, Add My Lights) are one more field of `Lighting`, so every change to them is a step the same way, from the card and over the bridge (`sun_sky`'s answer says "One undo step: Time of Day."). Switching it on is "Use Sun & Sky"; switching it off is named for what lights the model then ("Use My Lights", "Use Preset Lights"). Its Brightness and Shadows are the Look's own: a step keeps them when they were changed while the sun, or My Lights, lit the model.
  - **Another scene**: New Scene, Open and a recovery copy bring their own Look, and that is where undo of the lights starts from again; Undo across the Open brings back the scene that was there with its lights as they were left, and the steps of the lights made in it are still below it, as its strokes are.
  - **Over the bridge**: an answer that changed the lights says "One undo step: Add Light." among its notes (the lights' own commands, and `lighting` when it sets brightness, rotation, shadows or softboxes with My Lights in use); a call that is turned down makes no step; `undo` and `redo` name the step they took, for every kind of step ("Undid one step: Move Light."); `get_state` has `undo_next` and `redo_next`, the names of the steps one undo and one redo would take.
  - **Left out**: which light is picked, the dots being shown or hidden, and Shadow Detail are not steps. The removed light Put Back offers goes back and forth with the steps. Start Again From still asks for a second click, as the bin does before it deletes: it throws every light away at once. The tooltips that changed are in English only, as the rest of My Lights' are.
- **Over the bridge** (`app/bridge/lights.rs`, `agent/catalogue/lights.rs`): `lights` (lists them with every value; `use` preset or own, `copy_preset`, `follow_camera`, `light_from_around`, `put_back`), `add_light`, `change_light` (the light by number or name; `name`, `on`, `around`, `height`, `brightness`, `colour`, `size`, `shape`, `wide`, `tall`, `viewport_shadow`, and where it stands by what it lights: `aim_at` or `highlight_at` a place on screen, `aim_point` a point of the model), `remove_light`. `lighting` and `look_info` report them as `my_lights`. A light that is not there, a bad colour or shape, a place off the model and a ninth light are turned down in words, and a call that is turned down changes nothing.
- **For checking**: `--look mylights=N` (N lights of the user's: the preset's, more added or the last left out), `SCULPT_BENCH_LOOKS` (more rows for `--bench-render`, as `name:spec;name:spec`), `--demo-ui lights` (plays the dots, and then undo with a dot, a slider, a button and a name, the way a pen and the keys do, through the routines real input goes to, and prints a line a check: 67 checks), `SCULPT_OUT` (a run with arguments prints into that file, for a launcher that starts the app detached).
- **What was measured** (RTX 4090, base and new built from the same tree but for this work):
  - Presets, the fixed set of 120 viewport, refined and ray traced pictures (`--render-shots`, `--compare-shots`): every picture the same as before to the pixel, largest difference 0.
  - Presets, viewport speed (`--bench-render-ab`, best of 3, 1920 x 1080): new against base between 0.97x and 1.06x over 48 rows (1M and 5M triangles, every finish, moving and still, refining, ray traced), most at 0.99x to 1.01x. No slower.
  - Presets, path traced (oni, 2.1M triangles, 1280 x 720, 4096 samples, no denoiser, base then new then base then new): Studio five-point with softboxes 3.25 s before and 3.22 s after, softboxes off 2.96 and 2.97, Strip Studio 3.32 and 3.36. The same. Two runs of one build differ in 0.16% of pixels by up to 4 of 255 (the path tracer's pictures are not repeatable to the pixel), and base against new differ by just that much.
  - Switching to My Lights from Studio (five-point, softboxes, Follow Camera): the window, the plain, ray traced and path traced pictures all the same before and after but for a few pixels (under 0.005%) one step of 255 apart.
  - What a light costs, path traced (the same picture): 1 light 1.86 s, 3 lights 2.61 s, 5 lights 3.24 s, 8 lights 4.50 s: about 0.38 s a light for 4096 samples, an eighth of the five-light picture. Five of the user's lights cost what the preset's five do (3.24 s against 3.22 s).
  - What a light costs in the viewport (1M triangles, 1920 x 1080, moving): 1 light 1.91 ms a frame, 3 lights 1.96, 5 lights 2.00, 8 lights 2.02 (the preset 2.00). Still and refining, a sample: 5 lights 3.07 ms, 8 lights 3.30 ms.
  - Undo, over the bridge (oni, 2.1M triangles): 22 changes to the lights one after another (every setting of a light, add, remove, put back, the four settings for all the lights, Presets and My Lights) were 22 steps, each named in its answer; 22 undos and 22 redos gave back, each time, exactly what `lights` and `lighting` had answered after that change. A picture rendered before a change to the key light (place, brightness, colour) and one rendered after its undo: the same file byte for byte, ray traced (960 x 540, 32 samples) and plain (16 samples); the window's screenshot the same but for the Redo button. The picture after Redo: the same file as the changed one. A Remesh of one object, a light changed, a stroke on another object, then three undos and three redos: each took its own step, with the right object in hand and the right triangle counts each time.
- **Not done**:
  - The lights are softboxes at a studio's distance or discs far away, as the presets' are. There are no lamps inside the scene and no spotlight cones.
  - The preset's sun in the sky a glossy surface reflects (`sky_sun`) stays where the preset has it; Light From Around dims it with the rest.
  - The key of two of the four strip presets casts a slightly softer viewport shadow once it is the user's (its own narrow side, 9 or 10 degrees, where the preset uses its Light Size, 8). Ray traced and path traced pictures are the same.
  - With no light on, the plain viewport's model is darker than the ray traced one's: the plain mode has no light bounced off the floor. That is so for a preset turned down to nothing as well.
  - The dots are in the usual layout's build (`ui::build`). A layout that builds its own panels has to call `lights::markers` after them.
  - The new tooltips are in English only.

### Sun & Sky: daylight with no HDRI to load (2026-12-11)

The Lighting card's top row is now three buttons: **Presets**, **My Lights**, **Sun & Sky**. Sun & Sky lights the model with the sun and a blue sky. Its rows (`ui/sky.rs`): **Time of Day** (6:00 sunrise to 18:00 sunset, read out as a clock and how high the sun is: "9:00 am (45° up)"), **Sun Direction** (round the model in the world's own axes as My Lights has them, read out with words: "-40° front left"), **Haze** (0 clear to 1 hazy, with a word), **Brightness** (the look's own Brightness, as on the other two), **Show the Sky Behind**, **Shadows**, **Add My Lights**, and Shadow Detail. It starts at 9:00, from the front left, haze 0.15, sky behind: a mid-morning key from where a studio's key is.

- **The model** (`look/sky.rs`): Preetham, Shirley and Smits, "A Practical Analytic Model for Daylight" (SIGGRAPH 1999): Perez's five-number spread of brightness and of colour (x, y) over the sky, set by the turbidity, round the paper's zenith brightness and colour; turned to linear sRGB through XYZ. Haze maps to turbidity 2 to 8. The sun's own light is what gets through the air: the paper's Rayleigh and Angstrom (aerosol) transmittance along Kasten and Young's air mass, at 650, 570 and 475 nm for red, green and blue, normalised so a clear sun overhead is white; ozone, water vapour and the afterglow after sunset are left out. Time of Day sets only how high the sun stands (3° at the ends to 62° at midday, a sine between) and Sun Direction only which way it comes from, so the two never fight; morning and afternoon at the same distance from noon look alike. The sun's size is 0.53° clear, growing with haze to 8° (`sun_size`), which is what softens its shadow.
- **The sun is a light, the sky a picture, so the sun is counted once**: `Look::sky_uniform` (run last in `uniform`, after My Lights) puts the sun first in the light arrays (a light far away, `light_dir[0].w` the tangent of half its size, no softbox), so the plain viewport's one shadow map is drawn for it and the ray traced and path traced passes send shadow rays to its disc. Shadow strength is 1 (the sky fills the shadow). The sky is made on the CPU as an equirectangular picture, 512 x 256, its sun's place in the middle and **no sun disc** (the circumsolar glow of the model stays: it is sky), the ground below the horizon a warm grey lit by sun and sky (`sky_picture`; a test checks that the sky inside the sun's disc gives under 5% of the sun's light). The renderer puts it where a loaded HDRI goes (`render/sky.rs`, `Env::show_sky`), so the light from round about (its nine terms), reflections, the backdrop, HDRI Casts Shadows' picking (always on for the sky) and the path tracer all use it with no new shader code: `path.wgsl`, `ray.wgsl` and `sculpt_pbr.wgsl` are untouched. Sun Direction only turns the picture (the HDRI turn); a new picture is made only when Time of Day or Haze changes (on several threads; how long that takes while a slider is dragged was not measured).
- **The user's HDRI is never lost**: while the sky shows, the HDRI's picture is put aside in `Env` as it was (`aside`), and a new HDRI loaded meanwhile goes there too; Sun & Sky off puts it back, and `look.hdri` is never touched. The HDRI rows on the card are greyed with a note. The renderer reads `Look::environment_on / environment_ambient / environment_shadows` where it read `hdri.active() / ambient / shadows` (five places in `render/mod.rs`, the frame key among them), which are those very values while Sun & Sky is off. The last sky is kept while it is not shown (a thumbnail drawn without it), so coming back does not make it again.
- **Brightness**: the units (`UNITS`) were set by measurement (below) so clear midday on grey clay is as bright as Studio at Brightness 1. Toward sunrise and sunset the light falls away fast; the exposure makes up half of that drop in stops (`MAKE_UP`, as a camera's would part of the way), so an early morning is darker and warmer than midday but not black.
- **My Lights beside the sun**: off unless **Add My Lights** is ticked (greyed until there are lights of the user's). Then the user's lights that are on come after the sun, seven at most; the sun keeps the viewport's shadow. Follow Camera and Rotation (set under My Lights) move those lights; the sun stays where Sun Direction puts it. The tooltips say so. Presets and My Lights both switch Sun & Sky off; so does `lights` with `use`.
- **Saved** in the Look (`Look::sky`, serde default: a scene from before opens with it off and its uniform the same to the byte, a test checks).
- **Over the bridge** (`app/bridge/sky.rs`, `agent/catalogue/sky.rs`): `sun_sky` with `on`, `time_of_day` (hours) or `clock` ("9:30 am", "17:45", "noon", "sunset"), `sun_direction` (any number of degrees, wrapped round with a note: "sun_direction 400 is 40 degrees round the model."), `haze`, `brightness`, `sky_behind`, `with_my_lights`, `shadows`; out-of-range numbers are brought in with a note ("The sun is up from 6 am to 6 pm: 9:00 pm was taken as 6:00 pm.", "haze goes from 0 to 1: 3 was taken as 1."), a word that is not a time or a number is refused ("clock \"teatime\" is not a time: ...", "haze should be a number."). It reports the clock, sun height, direction in degrees and words, the direction toward the sun, its size and light. `lighting` reports it as `sun_sky`; `environment` says `hdri.sky_stands_in` and notes that HDRI settings given meanwhile are kept. `--look sky,skytime=7,skydir=-40,skyhaze=0.2,skybehind=off,skymylights`.
- **Measured** (RTX 4090, oni 2.1M triangles, grey plasteline clay, camera yaw 25 pitch 12, 960 x 540, model pixels only, transparent backdrop):
  - Mean brightness (sRGB, 0 to 1): Studio at 1, viewport 0.424, path traced 0.414; Sun & Sky at noon, haze 0.15, from the front left, viewport 0.387, path traced 0.414.
  - On and off again: the viewport picture before and after is the same to the pixel, without an HDRI and with one on and showing behind.
  - Old scenes: the fixed set of 120 pictures (`--render-shots`, base against new, `--compare-shots`), largest difference 0.
  - Viewport speed with Sun & Sky off (`--bench-render-ab`, 1M triangles, best of 5): new against base 0.96x to 1.07x over 26 rows, one outlier at 1.46x in the new build's favour (noise: the machine was shared). No slower. Nothing in the path tracer changed, so its speed with Sun & Sky off is as before.
  - The whole test suite: 1632 passed (11 new: `look::sky` and `app::bridge::sky`).
- **Looked at** (`target/w/sky/out/sheet-times.png`: 7:00, noon and 5:30 pm, clear and hazy, viewport and path traced, with the floor): the viewport's shadow points where the traced one does; shadows are crisp clear and soft hazy in both (`sheet-shadow-edges.png`); low sun is warm and long-shadowed, hazy mornings sepia, noon white with blue fill. With fog and a low sun behind the model (`sheet-fog3.png`), the haze glows warm toward the sun in the viewport preview and in the path traced picture, with only a faint shadow shaft below the model.
- **Not done**:
  - No sun disc anywhere in the picture: the sky shows a glow where the sun is but not the sun itself, and a mirror does not show it. (Drawing it in the backdrop only would be easy; in the sky picture it would count the sun twice.)
  - Beams through fog are faint: the sky's own light is not in the fog, and the sun is dim when low enough to be in the picture.
  - The viewport's soft shadow for a big hazy sun shows steps at its edge at few samples (the existing soft-shadow filter at that width).
  - Time of Day does not move the sun across the sky; Sun Direction does that alone. No latitude, date or night sky.
  - The tooltips are in English only.

### Order

Stage 1 → hand to Zane to try → 1b → 2 → 3 → 4. Each stage is its own commit(s) on `pathtrace`, merged at Zane's word.

---

## Order of work and hand-offs

1. Set up the worktree, a dev settings folder and a dev bridge config. Record `bench_render` numbers as the baseline.
2. Phase 1 (1.1 → 1.4), one commit per step with before/after screenshots. Tell Zane it's ready to try.
3. Phase 2 (2.1 → 2.3). Tell Zane it's ready.
4. Phase 3, in whatever order Zane picks.
5. For each hand-off, give Zane a short note: what changed, how to try it in the dev build, the bench numbers against the baseline, and anything that looks different in his existing scenes.
