# Path tracing study, 17 December 2026

The first speed change (`4ade077`) is confined to the path tracer. It leaves the scene format, material settings, sculpting viewport and sample count alone. The baseline was commit `ccd8439`. The main checkout's in-progress detail volume and material edits were outside this experiment.

## Where the time went

Every pair of random numbers for a light, a lens or a bounce used to walk the bits of a scrambled index. The index can have all 32 bits in use even on the first sample. Five shifts and XORs now compute the same second Sobol coordinate. A test evaluates the WGSL on each of the 32 single-bit inputs against the original recurrence. Both operations distribute over XOR, so those 32 inputs cover every possible index.

For a softbox, the old loop evaluated the surface for the sampling probability and again for the reflected light. Now the loop waits until it knows which side of the surface the light is on and gets both from one evaluation.

## Measured on an RTX 4090 with Vulkan

The same fluted knot (552,960 triangles) was drawn at 1,000 × 800, with a floor, 256 samples, bursts of eight, denoising off and no early stopping. The temporary harness used the app's renderer in an optimized Cargo test build. It alternated the order of the shaders and waited for the GPU before stopping each timer. These are medians of seven runs after one warm-up per shader. They exclude mesh upload, first-use compilation, readback and PNG encoding. The last pair of saved PNGs for each case matched in every RGB channel.

| Scene | Baseline | Optimized | Less time |
| --- | ---: | ---: | ---: |
| Terracotta, Studio | 189.6 ms | 145.1 ms | 23.5% |
| Brushed antique gold, Strip Studio | 244.8 ms | 189.0 ms | 22.8% |
| Warm grey clay, Sun & Sky | 195.2 ms | 171.7 ms | 12.0% |
| Amber resin, High Key | 905.3 ms | 787.7 ms | 13.0% |
| Gothic pewter, Dramatic with fog | 382.8 ms | 348.2 ms | 9.0% |

The temporary hidden-window benchmark process returned 2173 after writing its results. It also returned 2173 with an empty scene list, after GPU setup alone. The cause remains unresolved. The application's separate hardware ray test and standard binary tests exited normally. Treat the timings as evidence about steady-state sampling on this machine. Cold shader compilation sometimes took several seconds and the cache state differed between shaders.

## Faster first pictures

Open Render Picture or Shots with path tracing selected in a lit scene. The renderer starts preparing the current finish on a worker during setup. It skips speculative builds while sculpting and for painted emitters that need a GPU coverage measurement. Starting a picture immediately can still mean waiting for the first shader. Once single sampling is available the picture keeps accumulating while the faster multi-sample shader builds. Only completed samples count toward the requested total.

On this RTX 4090 the hardware test took 80 microseconds to queue a shader that took 2.39 seconds to build. How much of that wait disappears depends on time spent setting up the picture and the driver cache. The percentages above measure the earlier sampling change alone.

## Local lights

In Lighting → My Lights, enable Local Light, select Light This Spot and click a detail. Reduce Distance to concentrate light around it. The panel keeps its angular size and brightness at the target. Use Rendered View to judge shadows. The ordinary viewport approximates the panel. The target is relative to scene bounds and can shift if the bounds change. Aim at Scene Center resets it.

To reproduce the lighting comparison from this worktree in PowerShell, run the following commands.

```powershell
$env:SCULPT_SETTINGS_DIR = Join-Path $PWD 'target\test-settings'
cargo build --locked --bin sculpt -j 8
cargo test --locked --bin sculpt -j 8 warm_path_and_burst_on_card -- --ignored --nocapture
$env:SCULPT_SHOTS = 'path_local'
& .\target\debug\sculpt.exe --render-shots target/local-shots
```

The three 256-sample pictures matched their respective repeats pixel for pixel. Two 1,280 × 720 demo renders at 4,096 samples with denoising disabled took 2.06 and 1.92 seconds and also matched each other. Both picture commands exited normally. The separate viewport benchmark (`--bench-render 1000000`) printed all rows for 995,328 triangles and then returned 2173, as in the earlier hidden-window harness. The binary suite passed 1,665 tests with 38 ignored. The hardware test above passed separately.

## Adaptive sampling with Stop When Clean

Use Render Picture → Path Traced → Stop When Clean. This was already on by default. The sample count is a cap. Each 16 × 16 area gets at least 64 samples when the cap allows it. The brightness tolerance, check schedule and allowance for noisy pixels are unchanged.

Three things save work.

1. Reuse the full-precision sums already kept for the noise test. Divide each pixel's light and coverage by its area's actual sample count only when producing a picture. Skip the extra copy and running average between pictures. A fresh adaptive target also avoids allocating two RGBA32F averages and one RGBA16F sample, about 316 MiB at 3840 × 2160.
2. Count the plain areas that could still benefit from comparing filtered pictures for Intel's denoiser. Once fewer than 0.5% of all areas qualify, use the stricter grain test for the rest of the render. A remaining plain area can receive extra samples.
3. During shader compilation, stop the capture loop at the actual sample checkpoint. A requested batch may have produced just one sample. The frame budget still applies.

### Sampling time and detail

The baseline was `82f9178` with Stop When Clean enabled. A temporary harness rendered a 552,960-triangle fluted knot with fine ridges on an RTX 4090 at 1280 × 800 and a cap of 1,024. Each scene ran twice per build in opposite build order. Medians use the last four of six iterations from each run, eight measurements per result. The first 64 samples ran individually, then in batches of up to 16 ending at each noise check. The timer waited for the GPU and included noise checks and the built-in filter. It excluded shader warm-up, Intel's final denoise, readback and PNG writing. The harness printed all rows before returning 2173, the same unresolved exit code seen earlier. Other workloads ran on this machine. Fog timings varied the most between runs.

| Scene | Noise checks | Before | After | Average samples in both |
| --- | --- | ---: | ---: | ---: |
| Terracotta | Intel | 100.3 ms | 80.7 ms | 67.6 |
| Brushed gold | Intel | 255.0 ms | 232.8 ms | 125.4 |
| Pewter in fog | Intel | 275.1 ms | 248.9 ms | 146.7 |
| Terracotta | Built-in | 90.1 ms | 80.0 ms | 67.6 |
| Brushed gold | Built-in | 241.2 ms | 230.7 ms | 125.4 |
| Pewter in fog | Built-in | 251.4 ms | 235.2 ms | 149.7 |
| Terracotta | No denoiser | 165.2 ms | 151.8 ms | 105.0 |
| Brushed gold | No denoiser | 726.3 ms | 721.4 ms | 386.2 |
| Pewter in fog | No denoiser | 1413.9 ms | 1333.3 ms | 802.0 |

Against fixed 1,024-sample images with the built-in filter, high-contrast edge RMS error in 8-bit RGB levels stayed at 1.838 for clay, 1.979 for metal and 2.066 for fog. The two adaptive versions differed by at most one level per channel in these controlled runs. The fixed images matched exactly. A separate 8 × 8 experiment raised the metal edge error from 1.979 to 2.100 and was discarded.

To check a new scene, keep the camera, resolution, denoiser and lighting identical. Render a fixed high-sample reference with Stop When Clean off and two adaptive pictures. With Pillow installed, run `python tools/compare_render_detail.py reference.png before.png after.png`. It reports RGB error across the picture, on edges selected from the reference (at least 32 brightness levels across a 3 × 3 neighbourhood), in the worst 16 × 16 area and in the alpha channel. A flat reference has no edge score.

### Finished pictures

Separate `--render-picture` runs used a 442,368-triangle version of the knot at 1280 × 720 with a floor, softboxes, Intel CUDA denoising and a sample map. The app's render timer includes saving the PNG. With the driver cache warm, three alternating before and after pairs gave median times of 0.90 → 0.79 s for terracotta under Studio (12.2% less time) and 0.94 → 0.84 s for brushed antique gold under Strip Studio (10.6% less). A first gold run took 2.21 s. Startup and driver cache state matter. All picture commands exited normally.

Against fixed 4,096-sample references the before and after edge RMS errors were 1.884 for clay, 2.332 for metal, 1.476 for raw metal and 2.299 for clay with the built-in filter. All four comparisons and two transparent 973 × 651 cases had identical sample maps and differences of at most one 8-bit step per channel, including alpha. These tests cover the generated knot. Check other sculpts separately.

## Rendering controls and cache changes

The new image controls default to off, including when opening older files. Automatic changes affect shader preparation and acceleration structure reuse. For a fast starting point, keep Stop When Clean enabled and leave the sample cap high enough for difficult highlights.

| Where | What it does | When to use it |
| --- | --- | --- |
| Lighting → Sample Bounce Lights | Keeps the full studio rig at the first surface and picks two lights per subsequent surface from a weighted distribution. It needs at least three lights. | Try it for large studio rigs. Check indirect shadows for extra grain. |
| Render Picture → Path Traced | While the card is open, viewport draws queue the single-sample shader followed by the multi-sample shader. The renderer reuses compiled pipelines and parsed paint modules in memory. | Automatic. Starting immediately or changing finishes can still incur compilation time. Painted emitters requiring a coverage measurement wait until render time. |
| Floor → Reflection → GGX Reflection | Samples visible GGX microfacets and accounts for masking and grazing reflections. The floor stays a shadow catcher with adjustable reflection strength. Zero blur keeps the mirror path. | For a reflection that spreads out away from the contact point. Allow extra samples on rough floors. |
| Translucency → Forward Scatter | Biases the subsurface random walk forward while preserving the transport length. Zero scatters evenly. | Start around 0.35 for skin or wax. |
| Resin → Volume Haze | Scatters light inside the solid according to distance. Haze gives the scattering probability over one tint depth. Forward Scatter controls direction. | Use a closed mesh. Direct shadows use straight paths through the resin by default. Enable Caustics to focus studio light onto the floor. |
| Turntable → Path Traced → Temporal Denoise | Reprojects the previous frame, checks depth and normals, clamps to the local colour range and reduces history at edges or under motion. Works with either picture denoiser. | Requires Denoise. History starts empty on each recording and resets for mesh uploads, large camera jumps or projection switches. Skips fog and depth of field. Budget 32 extra bytes per pixel for history. |
| Rendered View | Reuses per-mesh ray tracing structures across edits. A transform updates the instance structure. Position, topology and visibility changes invalidate the affected mesh. | Automatic while the ray tracing resources are resident. |

### Measurements on the grooved knot

The eight original cases in the picture suite at 960 × 640, 128 and 512 samples each, had identical RGB pixels to d54814c with the new controls off. These were fixed-sample exports of the 442,368-triangle mesh with denoising off.

For timing, alternate both modes, discard the first pair and take the median of three further pairs. The exporter timer includes PNG saving. At 1280 × 800 and 2,048 fixed samples, five studio lights on the 442,368-triangle knot took 1.50 s either way. Eight custom lights on a 995,328-triangle version took 1.63 s with every light and 1.47 s with Sample Bounce Lights, a 9.8% reduction. The eight-light modes differ by 0.128 RGB RMS at 2,048 samples. Timings vary with scene, driver cache and competing workloads.

Against that eight-light 2,048-sample full-light reference, errors in 8-bit channel values were as follows. Lower is better. The 128-sample shortcut does not match the 256-sample result on fine edges.

| Fixed samples | Lights on bounces | RGB RMS | Edge RMS | Worst 16 × 16 RMS |
| ---: | --- | ---: | ---: | ---: |
| 128 | Two | 0.578 | 1.529 | 4.537 |
| 128 | All | 0.509 | 1.152 | 2.392 |
| 256 | All | 0.381 | 0.815 | 1.768 |

For a 40-frame 576 × 384 terracotta turn with the built-in denoiser, 16-sample RMS against the 256-sample sequence changed from 1.575 to 1.567 after temporal filtering. Frame-to-frame changes in the residual had RMS 2.024 before and 2.017 after. The improvement is small. Frame one matched exactly. A separate 28-frame Intel run completed. Check moving highlights and the loop seam on the intended scene.

The GPU cache test measured 1.24 s to make the single-sample pipeline and 1.49 s for the multi-sample one, with repeat lookup below a microsecond. This measures preparation cost and reuse. How much gets hidden depends on time spent setting up the picture. The edit benchmark used four unique meshes and five instances. Mask and transform edits rebuilt zero meshes, hiding faces or replacing one mesh rebuilt one, and releasing everything rebuilt four. The incremental and rebuilt PNGs had identical SHA-256 hashes. The standalone render-shots harness still returned 2173 after writing both images, as in the earlier benchmarks. The picture and recording exports exited normally.

### Repeat the checks

Use an isolated worktree with Python and Pillow. Each picture run needs a fresh output directory. The suite uses the demo scene unless given `--model path/to/model.stl`. It writes commands, measurements and comparison results to `timings.txt`. Timings use the median of the candidate runs. Quality compares the last candidate with a fixed-sample reference. Give both sides the same material options to measure noise alone.

```powershell
$env:SCULPT_SETTINGS_DIR = Join-Path $PWD 'target/test-settings'
cargo build --locked --bin sculpt -j 8
python tools/bench_pictures.py target/debug/sculpt.exe target/pictures
python tools/bench_pictures.py target/debug/sculpt.exe target/lights --scenes five eight --look samplebounces
python tools/bench_pictures.py target/debug/sculpt.exe target/materials --scenes floor skin wax resin --adaptive --denoise intel --samples 256 --look 'floorggx,scatterforward=0.35,volumehaze,resinhaze=3' --reference-look 'floorggx,scatterforward=0.35,volumehaze,resinhaze=3'
cargo test --locked --bin sculpt -j 8 warm_path_and_burst_on_card -- --ignored --nocapture
$env:SCULPT_SHOTS = 'path_edits'
target/debug/sculpt.exe --render-shots target/edits
Get-FileHash target/edits/*.png
Remove-Item Env:SCULPT_SHOTS
```

For a turntable, use `--record-loop target/frames --loop-frames 40 --loop-size 576x384 --render-path --render-samples 16 --render-quick-denoise --loop-temporal` with a lit model and matcap off. Omit `--loop-temporal` for the baseline. Use a fresh directory and 256 samples for a reference. The filter is conservative by design. Review a painted sculpt under the lighting intended for export before choosing a lower sample cap.

## Camera and reflection sampling

These changes apply automatically to path tracing. They leave interactive sculpting, matcaps, sample caps and the denoisers alone.

- The first 256 camera positions cover both sides of edges more evenly. A progressive set keeps the first sample at the pixel centre, then the sequence continues with Halton for longer exposures. Each pass prepares the offsets once, including bursts that cross sample 256. The shader reads two offsets per uniform row. The generator in `tools/camera_samples.rs` can rebuild `src/render/path/camera.in` with `rustc -O`. The camera tests compare coverage against exact areas cut by lines through one pixel and check every slot of a burst.
- For a predominantly glossy surface, the first direct lighting sample favours the part of each softbox near the mirror direction. A change-of-area weight preserves the contribution of the whole rectangle. Direct lighting and bounced hits still use the same complementary weights. The shared surface code covers both painted and bare objects.
- The first front-facing resin reflection accounts for a visible panel's Fresnel-weighted light whether the ray then reflects or refracts. The next ray skips that direct panel contribution to avoid counting it twice. A fading floor can partially cover the panel. Fog uses the original path.
- With Stop When Clean, softboxes and denoising together, brushing progressively tightens the noise allowance by up to 10%. Without the margin, the brushed test scene stopped at about 89 samples per pixel instead of 96 and its edge error rose from 2.81 to 2.93.

### Detail tests

The previous build was `7f0371f`. The same 442,368-triangle knot, 960 × 640 view, studio rigs and image comparison method were used on both sides. A separate test build kept the previous Halton camera and lighting shader and used a different per-pixel scramble for its 8,192-sample raw references. This avoids giving either renderer the same random sequence as the reference. A 2,048-sample reference covered the painted demo sphere. All values below are RMS errors on high-contrast pixels, measured in 8-bit RGB values. Each pair gives previous then new. Lower is better.

| Scene | 64 raw | 128 raw | 256 raw | 128 Intel denoised |
| --- | ---: | ---: | ---: | ---: |
| Amber resin | 35.22 → 31.11 | 26.55 → 23.55 | 19.57 → 17.37 | 17.81 → 15.85 |
| Brushed gold | 6.71 → 6.15 | 4.78 → 4.40 | 3.43 → 3.17 | 4.31 → 4.09 |
| Reflective floor | 5.04 → 5.00 | 3.66 → 3.57 | 2.61 → 2.58 | 3.03 → 2.94 |
| Terracotta | 2.69 → 2.59 | 1.93 → 1.85 | 1.35 → 1.34 | 1.92 → 1.86 |
| Painted sphere | 2.12 → 1.85 | 1.42 → 1.30 | 1.01 → 0.99 | — |

At 1280 × 800 and 1,024 fixed samples without denoising, warm median exporter times were 2.45 → 2.31 s for amber resin, 0.78 → 0.79 s for brushed gold and 0.74 → 0.76 s for terracotta. Each scene used four alternating pairs with the first pair excluded. These are short runs on one machine. The consistent gain is in edge quality at a given sample count. The new 128-sample renders still have more edge error than the previous 256-sample renders. Keep the higher cap for close-up highlights.

### Stop When Clean and Intel denoising

At 960 × 640 with a cap of 1,024, the final brushed gold test averaged about 93 samples and measured 2.80 edge RMS, compared with 96 samples and 2.81 before. Averages estimated from the eight-bit sample maps are approximate. With the same settings the other edge errors changed from 10.00 to 9.38 for resin, 2.31 to 2.28 for the floor and 1.95 to 1.89 for clay. These comparisons use the independent raw references above. Matching an old error score on one model does not guarantee equivalent results on other sculpts.

### Choosing a sample count

Render Picture now offers 128 between 64 and 256. The default stays at 256. For the knot, 112 raw samples on resin scored 7.62 RGB RMS and 25.01 edge RMS versus 7.72 and 26.55 at 128 before. Brushed gold at 120 scored 1.39 and 4.58 versus 1.42 and 4.78 at 128 before. Those intermediate counts are available through `--render-samples`. Actual export time also depends on shader preparation, denoising and saving the file.

## Resin caustics and surface imperfections

All four strengths start at zero, including when opening a look saved by an older build. Turn off Matcap to see the material.

- **Material → Resin → Caustics** controls the fraction of direct transmission that follows refracted paths to the floor. Enable Floor and use Rendered View or a Path Traced picture. Start with a closed, polished shape, small lights and 70% caustics. Rotate the lights to move the concentrated highlights. Amber tints them, and haze or a rough surface makes them less distinct.
- **Material → Surface Imperfections** changes reflected highlights by varying the local polish. Try 20% Scratches, 10% Fingerprints and 25% Roughness Variation under a strip light. Pattern Size appears when any of those sliders is active. The three projections blend in object space, so the marks follow the sculpt without UVs. The effect applies across the look, including painted finishes. It leaves the mesh and paint data intact.

To reproduce the clear sphere lighting, use `--look "matcap=off,light=studio,gradient=off,backdrop=0.31,shadows=on,floor,finish=resin:clear,rotation=225,softboxes=off,softness=0.06,caustics=1"`. For worn metal try `--look "matcap=off,finish=metal:antique_gold,light=strip_studio,softboxes=on,scratches=0.2,fingerprints=0.1,roughnessvariation=0.25,wearscale=1"`.

### Scope and cost

The first sample traces 4,194,304 light paths through the global resin finish, with up to ten surface interactions. The paths account for refraction, Fresnel losses, total internal reflection, tint, haze attenuation and surface roughness. A filtered 512 × 512 RGB map captures the light hitting the floor. Its two buffers within one allocation use 6 MiB. The renderer reuses the result across camera samples, including with Stop When Clean. Increasing the sample cap cannot sharpen the map. Fine patterns can soften, especially with a large floor. This pass covers studio lights and the floor only. HDRI illumination, reflections from metals, individual painted patches and light landing on other objects are outside its scope.

Warm median exporter times at 1280 × 800, 256 fixed samples, with softboxes and no denoising, came from four alternating pairs per scene with the first pair excluded.

| Scene | Off | On | Change |
| --- | ---: | ---: | ---: |
| Clear sphere, Studio, 100% caustics | 0.95 s | 1.14 s | +0.19 s |
| 442,368-triangle gold knot, Strip Studio, all three imperfections | 0.56 s | 0.57 s | +0.01 s |

The knot used 80% scratches, 85% fingerprints, 60% roughness variation and 1.2× size. The 0.01 s difference is within run-to-run variation. These measurements cover one GPU and two scenes. A close-up with more shaded pixels can cost more.

### Checks

Run `python tools/check_render_optics.py target/debug/sculpt.exe target/optics-check` with Pillow, a ray tracing GPU and a new output directory. It checks for concentrated light beyond the silhouette, unchanged output without a floor, each wear control, painted finishes, and alpha coverage with adaptive sampling and denoising. With all effects disabled, five 960 × 640 raw renders at 128 samples matched the RGB pixels from `5c7878d` exactly. They covered clear and gold spheres, amber and gold knots, and the painted demo sphere.

## Spotlights and beams for mechanical details

In **Lighting → My Lights**, select a light, turn on **Spotlight** and use **Light This Spot** to pick a socket, edge or section of cable. The lamp orbits that target. Switching Spotlight off restores the panel mode. Existing lights start with Spotlight off.

- **Cone Angle** is the full opening from 3° to 150°. Try 25° and Distance 1.65. Size still controls shadow softness and the reflection of the source.
- **Feather** softens the outer part of the cone. Zero gives a hard cutoff. Try 40% for a broad polished rib and a smaller value to isolate an engraving.
- **Fog Beam** multiplies the light scattered by atmospheric fog from this lamp, from 0× to 8×. At 1× the light uses its ordinary intensity. Higher values are artistic boosts. The direct light on the metal stays the same. The button **Add Light Fog** sets the scene fog to 12% when it is off. Fog is shared by the rig and still attenuates light when the beam is at zero.

The cone is projected from the centre of the panel. The lit viewport clips the camera ray to the cone and estimates scattering in six intervals of equal visible fog. This preview omits shadows in the air and multiple scattering. Use Rendered View or a path traced picture to see the model interrupt the beam. A Matcap hides the lighting.

The bridge exposes `spotlight`, `cone_angle`, `feather`, `beam` and `distance` on `add_light` and `change_light`, alongside the existing aim controls. Set scene fog through `environment`. For the command line, the spotlight options apply to the first of My Lights. The warm key and cool rim example uses `--look "matcap=off,gradient=off,backdrop=0.095,shadows=on,softboxes=on,grain=0,finish=metal:gothic_pewter,light=cinematic,mylights=3,fog=0.15,fogtoward=0.22,spotlight,beam=7,spotdistance=1.65,coneangle=25,feather=0.4,exposure=1.45,scratches=0.25,roughnessvariation=0.18"`.

### Checks and timings

Run `python tools/check_render_spotlights.py target/debug/sculpt.exe` with Pillow and a ray tracing GPU. It checks cone width, edge softness, unchanged dry lighting at different beam gains and increased light in the air outside the silhouette in both preview and path tracing.

On a 391,144-triangle ribbed spine at 1080 × 1080 and 256 fixed samples without denoising, the warm median export took 0.59 s with the standard panel, 0.59 s with the spotlight, and 0.74 s with the spotlight and 15% fog. Four rounds rotated the order, excluding the first round from the median. These short runs measure one scene on one machine. A separate 128-sample control kept fog on and spotlights off. Its RGB pixels matched the previous build exactly.

## Biomechanical finishes

**Material → Metal** and the metal material editor share four new sliders. They start at zero in new and older materials. They use the existing surface curvature and object-space pattern, so the effects follow the sculpt as the camera moves. No UVs are required.

| Control | Effect | Starting point |
| --- | --- | --- |
| Burnish | Polishes raised ridges back to bare metal. Edge Wear still controls how much of the original coat wears away. | 70%, with Edge Wear at 1.6× |
| Grime | Leaves uneven dark residue in grooves and pits, dulling their reflections. | 55% |
| Oxidation | Builds rough patches that range from iron oxide to green patina according to the preset's base colour. | 40% for scattered patches or 64% for heavy wear |
| Heat Tint | Colours exposed metal in bands of straw, violet, blue and teal. | 35% |

Try Worn Steel for visible temper colours or Gothic Pewter for polished edges. Detail changes sensitivity to curvature. Pattern Size and Shuffle Pattern affect the wear and heat fields. These are artistic approximations. The colours do not identify the alloy or its physical temperature. The grime uses local geometry and noise, so two separate parts touching do not automatically produce a dirt line.

**Glow → Power Seams** adds narrow lines in concave areas and paired, interrupted bands in model space. Coverage changes line width and how much of the pattern is lit. Pattern Size controls spacing. For manual placement use **Glow - Power Seams** from the paint library. The generated bands may cross parts of a sculpt that have no carved joint. Own Colour changes the light, Bloom spreads the halo and Cast Light controls illumination of nearby surfaces in path tracing. The default is static. Move Pulse above 1× for a breathing effect and use Speed to set its rate.

The MCP command `finish_adjust` accepts `finish="metal"` with `edge_wear` (0–2) and `burnish`, `grime`, `oxidation`, `heat_tint` (0–1) in `values`. Use `finish` with `glow_preset="seams"` and optionally `glow_colour`. Adjust the glow separately with `finish_adjust` and `finish="glow"`.

The combined spine example uses `--look "matcap=off,gradient=off,backdrop=0.095,shadows=on,softboxes=on,grain=0,finish=metal:gothic_pewter,light=moody,exposure=0.65,edgewear=1.6,burnish=0.72,grime=0.72,oxidation=0.43,heattint=0.48,scratches=0.2,glow=seams,bloom=on,glowintensity=0.72"`.

With the 391,144-triangle mechanical spine at 1080 × 1080 and 256 fixed samples without denoising, warm median export times were 0.62 s for Gothic Pewter, 0.66 s with the wear, heat and oxidation settings above, and 0.66 s with Power Seams and bloom added. Four rounds rotated the order, excluding the first round. The first exports took 3.28, 2.77 and 4.21 s respectively. These short runs overlapped other test work and the ranges overlap, so the small differences are approximate. At 850 × 850 and 128 raw samples, three controls with the new effects off matched the previous build's RGB pixels exactly, covering Gothic Pewter, Antique Gold and Antique Silver with Inner Light.

## Reflected floor and indirect lighting

The path tracer now weights the diffuse sky and glossy environment separately for each colour channel, using the surface response for the direction sampled. Previously, when HDRI Casts Shadows was off, whichever component picked a direction determined the sky lighting for both components. This affected finishes that mix metal and diffuse coatings. The existing HDRI importance sampler continues to use its separate ambient and reflection strengths.

When a bounce reaches the floor it uses the same visibility calculation as a camera ray. All studio lights, sky occlusion, coloured transmission, glow and focused resin light can now appear in the reflected floor. Previously only the key light cast a shadow there. The indirect path ends on the diffuse floor, retaining the studio backdrop colour even for transparent exports. This keeps the floor a shadow catcher and avoids recursive mirror reflections. Highly reflective secondary surfaces also use the existing softbox sampler that favours the mirror direction.

### Detail and convergence

For each build the same 391,144-triangle mechanical spine was rendered at 896 × 896 with the original material presets and 4,096 raw samples for reference. The numbers below are RMS differences in 8-bit RGB against each build's own reference, before and after the change. This measures convergence to each lighting model. It does not establish an absolute ground truth. The reference includes the early samples. The previous build was `a766b17`.

| Material and lighting | 128 raw | 256 Intel denoised |
| --- | ---: | ---: |
| Gothic Pewter, Studio | 0.500 → 0.477 | 0.411 → 0.390 |
| Gothic Pewter, Strip Studio | 1.098 → 1.092 | 0.768 → 0.765 |
| Antique Silver, Strip Studio | 1.541 → 1.432 | 1.038 → 0.976 |
| Gothic Pewter, Studio with floor | 0.723 → 0.710 | 0.466 → 0.465 |
| Worn Steel, Studio with floor | 1.204 → 1.180 | 0.842 → 0.823 |

Run `python tools/check_render_transport.py target/debug/sculpt.exe` with Pillow and a ray tracing GPU. It measures two strips inside the silhouette of the default sphere. The reflected floor should darken near contact even with the studio lights switched off. In the sky-only case the mean brightness of the two strips was 87.4 and 116.3 before, then 80.8 and 49.4 after. The previous renderer fails this test.

At 1080 × 1080 and 256 fixed samples without denoising, the warm median exporter times for Studio with Gothic Pewter were 0.57 s in both builds without a floor and 0.62 s in both with the floor. Each scene used four alternating pairs, excluding the first pair. The extra shadow rays can still cost time on longer renders. The single 4,096-sample pewter floor reference at 896 × 896 took 2.31 s before and 2.44 s after.

## Floor contact and denoising

The path tracer weights sky and studio visibility by their contributions to a matte floor. The existing Contact Shadows switch adds local darkening on opaque objects' floor shadows, including the floor in reflections. The sky ray finds the nearest blocker instead of stopping at the first intersection. Its influence is strongest within 8% of the floor fade radius and falls smoothly to zero at 32%. This is an artistic approximation scaled to the scene bounds. Resin retains coloured transmission. Floor Shadow at zero now removes the sky shadow too.

The built-in filter estimates depth slope from the smaller change on each axis to keep separated surfaces apart. Both denoisers use the same luminance coefficients as the tracer. Intel denoising on exports now blends back some of the original colour when the brightness change exceeds two estimated standard errors plus a small tolerance. The blend ramps up with sample count and uses each adaptive tile's actual count. A single unusually bright path increases the error estimate, keeping that pixel filtered.

Edge RMS against a raw 4,096-sample reference, 896 × 896 mechanical spine without a floor, before and after. The mask selects pixels where the reference brightness spans at least 32 levels in a 3 × 3 window. Lower is better.

| Finish and lights | Intel 64 | Intel 256 | Built-in 64 | Built-in 256 |
| --- | ---: | ---: | ---: | ---: |
| Gothic Pewter, Studio | 2.5713 → 2.5261 | 1.3431 → 1.2755 | 2.9019 → 2.8750 | 1.5924 → 1.5717 |
| Gothic Pewter, Strip Studio | 4.8694 → 4.8665 | 2.4907 → 2.4903 | 5.2622 → 5.2409 | 2.9397 → 2.9093 |
| Antique Silver, Strip Studio | 5.2456 → 5.2358 | 2.8636 → 2.8628 | 5.7197 → 5.7101 | 3.1365 → 3.1106 |

The extended transport check measured 47.1 levels of darkening under the sphere when Contact Shadows was enabled and 0.2 levels at the far strip. With Floor Shadow at zero, the switch made no difference. On the Gothic Pewter spine with floor, the 256-sample Intel export at 1080 × 1080 took 1.00 s before and 1.02 s after (median of three alternating pairs after warm-up). At 896 × 896, RGB RMS against each build’s own raw 4,096-sample floor reference fell from 0.465 to 0.440. This compares convergence, since the shadow itself changed.

## Finer adaptive sampling

Stop When Clean now stops one 8 × 8 tracing workgroup at a time. The trace pass skips complete groups and avoids writing an intermediate texture during adaptive sampling. The resolve pass already reads the accumulated light and alpha. Fixed sampling still writes the texture. The additional area counts cost 48 KiB at 1,024 × 1,024, with a further 192 KiB of history when comparing denoised frames.

The first 8 × 8 trial with the old noise limit reduced average Worn Steel samples from 92.23 to 84.11 at a 1,024 cap but raised edge RMS from 2.4651 to 2.5291. The final limits are 0.062 with denoising and 0.017 raw. Every pixel must pass the grain test unless a plain tile passes the existing stability test, whose ceiling follows the denoised limit. A single bright edge can still run to the cap. The first check remains at 64 samples. It uses the grain test alone. If more than 10% of tiles remain, Intel exports can use the existing stability comparison on subsequent checks. Once at most 10% remain, further checks use grain alone and wait for at least 64 more samples or half the count so far, subject to the cap. The extra interval stops growing at 256, then the usual quarter-count schedule takes over when it is longer. This saves GPU synchronizations and may give the last few tiles additional samples.

Studio lights with softboxes and a floor, 896 × 896 mechanical spine. The two builds share the same fixed 4,096-sample raw references. RGB and edge RMS are in eight-bit levels using the reference edge mask described above. Average samples are estimates decoded from the square-root sample maps.

| Finish | Cap | Filter | Average samples | RGB RMS | Edge RMS |
| --- | ---: | --- | ---: | ---: | ---: |
| Gothic Pewter | 256 | Intel | 67.04 → 67.38 | 0.6135 → 0.5877 | 1.8047 → 1.6803 |
| Worn Steel | 256 | Intel | 78.71 → 76.69 | 0.9384 → 0.9179 | 2.8963 → 2.8240 |
| Gothic Pewter | 1,024 | Intel | 69.57 → 69.61 | 0.6034 → 0.5741 | 1.7544 → 1.6093 |
| Worn Steel | 1,024 | Intel | 92.23 → 92.38 | 0.8352 → 0.7873 | 2.4651 → 2.2701 |
| Worn Steel | 512 | Raw | 134.92 → 127.34 | 0.6376 → 0.6358 | 1.6944 → 1.6929 |

At 1,024, 448 of the 3,136 original Worn Steel tiles contained multiple final sample counts. All 8 × 8 tiles had uniform counts. A fixed 256-sample Gothic Pewter export matched in every RGB channel. The 973 × 651 transparent built-in filter test retained the full alpha range, with alpha RMS difference 0.064 levels between adaptive versions.

Warm median export seconds across four alternating pairs per case, including the sample map. At identical caps the finer sampler improved edge accuracy, with little change in export time. The first run after shader compilation can take longer.

| Finish | Cap | 16 × 16 | 8 × 8 |
| --- | ---: | ---: | ---: |
| Gothic Pewter | 256 | 0.750 | 0.765 |
| Worn Steel | 256 | 0.790 | 0.800 |
| Gothic Pewter | 1,024 | 0.860 | 0.885 |
| Worn Steel | 1,024 | 0.960 | 0.955 |

With the new cap set to 512 for a separate comparison, Gothic Pewter measured 0.5773 RGB RMS and 1.6267 edge RMS. Worn Steel measured 0.8311 and 2.4635. Both compare favourably with the original 1,024 cap on these renders. Keep the existing defaults as results on other geometry may differ.

Four further alternating pairs comparing the original 1,024 cap with the new 512 cap measured median export times of 0.855 → 0.790 s for Gothic Pewter and 0.920 → 0.880 s for Worn Steel. The cap is an upper bound. Halving it only affects the areas that still needed more samples.

## Multi-bounce metallic reflections

The path tracer already followed eight bounces. A glossy reflection off a surface with metallic at least 0.5 can now extend the path one segment at a time, up to 16. Each additional segment needs its own qualifying hit. Matte scattering, the diffuse floor, fog and glass cannot grant extra segments. At the existing roulette stage, glossy metal samples survive with probability equal to the square root of the largest remaining RGB throughput channel, clamped to 0.05 through 1. The surviving sample is divided by that probability. This reduces the weight of individual survivors in repeated reflections. The bounded depth and existing indirect clamp remain approximations. Deep reflective geometry can cost more.

Run `python tools/check_render_metal.py target/debug/sculpt.exe` with Pillow and a ray tracing GPU. The generated scene contains 39 parallel polished plates and no direct lights. In the raw 1,024-sample image, mean brightness in the gaps went from 31.60 to 40.18 on an eight-bit scale. The next strip had 827 pixels at brightness 0 or 1 before and 253 after. A separate matte control on 21 plates at 128 samples matched in every RGB channel.

Mechanical spine at 896 × 896. Both versions are compared to a shared 4,096-sample raw reference from the new renderer for each scene. This measures agreement with the longer-path target. Absolute physical accuracy is untested. Edge RMS uses the same mask as above. Warm median time includes saving the 256-sample Intel-denoised export, with four alternating pairs.

| Material | 128 raw RGB RMS | 256 Intel RGB RMS | 256 Intel edge RMS | Seconds |
| --- | ---: | ---: | ---: | ---: |
| Polished metal, Strip Studio | 6.9949 → 6.4626 | 5.5774 → 4.9629 | 16.6368 → 14.7945 | 0.810 → 0.820 |
| Antique Silver, Strip Studio | 1.4329 → 1.4057 | 0.9770 → 0.9621 | 2.8654 → 2.8242 | — |
| Worn Steel, Studio with floor | 1.0797 → 1.0770 | 0.7956 → 0.7949 | 2.4829 → 2.4828 | 0.865 → 0.870 |
| Gothic Pewter, Studio with floor | 0.5390 → 0.5390 | 0.4398 → 0.4399 | 1.1564 → 1.1569 | 0.855 → 0.830 |

With Stop When Clean enabled at a 256-sample cap, edge RMS went from 16.6488 to 14.8042 on the polished spine, 2.8238 to 2.8230 on Worn Steel, and 1.6802 to 1.6813 on Gothic Pewter.

## Subpixel detail

The first 256 camera positions now give extra weight to horizontal, vertical and diagonal projections during the last 200 iterations of the offline optimizer. The outermost positions also close gaps across pixel boundaries at 64, 128 and 256 samples. The first ray stays at the centre. The sequence after 256 is unchanged. Regenerate the table with `rustc -O tools/camera_samples.rs -o target/camera_samples.exe` and redirect its output to `src/render/path/camera.in`.

Stop When Clean checks the first-hit guides as well as luminance. A tile with fractional coverage and a shortened average normal stays open until at least 128 samples, subject to the requested cap. Both noise tests skip the white, vertically oriented guides of the fading floor and backdrop. The guard can only protect geometry a ray has already found. Fully opaque interior detail still relies on camera placement and the existing noise tests.

Run `python tools/check_render_wires.py target/debug/sculpt.exe` with Pillow and a ray tracing GPU. On a transparent 769 × 769 grid of 196 thin ribbons at four orientations and six widths, the original 4,096-sample reference gave these alpha RMS errors in 8-bit levels.

| Samples | Previous | New |
| --- | ---: | ---: |
| 64 fixed | 1.1106 | 0.9669 |
| 256 fixed | 0.4108 | 0.3072 |
| 256 cap, Stop When Clean | 1.0987 | 0.5746 |

The adaptive grid averaged 80 samples instead of 65. The final GPU test using its own 4,096-sample reference measured 0.3024 fixed and 0.5780 adaptive. At 256 fixed, the oblique 22-degree quadrant alone increased from 0.3711 to 0.4199. All four quadrants improved with adaptive sampling.

On the 896 × 896 spine with Intel denoising and a 256-sample cap, the new floor exclusion brought the initial trial's average down from 90 to 69 on Gothic Pewter and from 99 to 78 on Worn Steel. The previous build averaged 67 and 76. Against the original 4,096-sample references, edge RMS went from 1.6813 to 1.6548 on pewter and 2.8230 to 2.8201 on steel. Highly polished metal varied with the reference sequence. Edge RMS rose from 14.8042 to 15.2159 against the old reference and fell from 15.0482 to 14.9741 against the new one.

Warm median exporter times over four alternating pairs, including the sample map, rose from 0.77 to 0.79 s for Gothic Pewter and from 0.79 to 0.83 s for Worn Steel.

## Soft HDR highlights

Choose **Backdrop & Effects → Tone Curve → Soft HDR** on desktop, set `tonemap` to `soft_hdr` through the Look command, or pass `--look tonemap=soft_hdr`. The selection is saved with the scene. New scenes still use PBR Neutral and the previous shader indices are unchanged.

Soft HDR maps the renderer's linear HDR lighting into the existing display and PNG range. It keeps the PBR Neutral shadow offset and the same response up to a peak of 0.58 after the offset. Above that, an inverse-square-root shoulder with matching slope at the join leaves more steps for the brightest reflections. It scales all channels together, then gradually mixes in white as the light increases. A second shoulder protects bright silhouettes where the ungraded background contribution would otherwise put a highlight back over white. Its threshold respects the brightest channel of the chosen backdrop. The curve leaves alpha alone. Later adjustments such as a high contrast grade, grain or a colour table can still push values into clipping. Output remains 8-bit sRGB.

Use `python tools/check_render_hdr.py target/debug/sculpt.exe` with Pillow and a ray tracing GPU for the sphere test. The comparison uses a fixed camera, exposure, light rig and material, checks midtones on the fully covered sphere, compares transparent alpha, and verifies the background at two exposures.

At 896 × 896 and 256 samples with Intel denoising, count pixels where any channel reaches 255 in the exported image. PBR Neutral gave 665 on polished metal, 446 on Antique Silver, 474 under coloured lights, 40 on Worn Steel, 13 on Gothic Pewter with the floor and zero on pewter under strips. Soft HDR gave zero in all six. On the sphere with bloom and vignette disabled, the count fell from 2,432 to zero, with identical alpha. With the default vignette the white backdrop corner measured 235 under both curves. With vignette off it stayed at 255.

Across four alternating pairs in the new build, excluding the first pair for warm-up, median exports took 0.80 s under both curves for polished metal. The Gothic Pewter floor scene took 0.82 s with PBR Neutral and 0.86 s with Soft HDR. Both PBR Neutral exports matched the earlier build pixel for pixel.

## Temporal detail filtering for recorded camera moves

Temporal Denoise remains opt-in for path-traced recordings. Each of four reprojected taps must match depth, normal and either the current colour or the smooth estimate within a noise-dependent allowance. Direct blending fades out on edges and is clipped to the current neighbourhood. History also helps decide how much detail to recover, with a separate cap on the correction. The wavelet filter reuses its surface buffer after the last pass. Live view and still output do not use recording history.

Gothic Pewter spine, 448 × 448, 120 frames, Soft HDR and built-in denoising at 16 samples against a separate 256-sample sequence with temporal off. Values are RMS in 8-bit Pillow L over the central 304 × 304 crop. Flicker measures consecutive changes in signed error against the corresponding reference frame.

| Lighting | Image error before → after | Flicker before → after |
| --- | --- | --- |
| Studio with floor | 2.2219 → 2.1999 | 2.9668 → 2.9584 |
| Strip studio | 3.1389 → 3.1375 | 4.3368 → 4.3354 |

These gains are small. For studio reference pixels at or above 160, error rose slightly (12.28 → 12.29 with signed differences clipped to −128…127). All 120 strip frames with temporal disabled matched the prior build exactly. Four alternating 120-frame strip exports per build took 3.72 s median before and 3.82 s after, including startup and PNG output with other tests running. No speedup established.

Run `python tools/check_render_temporal.py target/debug/sculpt.exe` with Pillow and a ray tracing GPU. Optionally append a mesh path. The test checks that history starts empty, changes a slow turn and is ignored for 30-degree jumps. Both the default sphere and the spine passed. A separate 28-frame run with Intel requested completed.

## GPU scheduling and glossy panel sampling

Stop When Clean now appends each open tile ID to the second half of the area buffer, using the same atomic increment that counts open tiles. This costs four extra bytes per 8 × 8 tile and no additional GPU readback. Both grain checks and filtered-picture checks refresh the list. Above half occupancy the path pass keeps the regular grid. Below that threshold or at half occupancy the GPU launches one group per open tile with padding at the end of long lists. When all tiles have finished, only the resolve is needed. The shader reconstructs the original pixel coordinates before generating any random numbers. A fresh picture, resize or failed check invalidates the schedule.

On the 896 × 896 spine with a 256 cap and Intel denoising, the scheduler alone reproduced every pixel and every sample-map value for Gothic Pewter, Worn Steel, Antique Silver and polished metal. After 64 samples the pewter case had 664 of 12,544 groups left. The previous shader already skipped rays in closed groups, so fewer groups dispatched does not imply a comparable reduction in render time.

Glossy softbox samples use a narrower distribution around the mirror direction. The per-axis minimum width went from 0.85 to 0.42 and the roughness multiplier from 4 to 2.5. The inverse area correction and complementary light and reflection weights are unchanged. This applies only when the specular lobe probability exceeds 0.8 and there is no scattering. A spherical-cap normal sampler and an alternative using warped panel densities in both MIS weights were tested separately and dropped after regressions.

RGB RMS on the same spine against the earlier 4,096-sample raw references. Edges use the reference 3 × 3 greyscale range of at least 32 levels. Each pair compares the prior build with the combined changes.

| Finish | 128 raw | 128 raw edges | 256 adaptive Intel | 256 adaptive Intel edges |
| --- | --- | --- | --- | --- |
| Gothic Pewter | 0.5433 → 0.5394 | 1.5680 → 1.5490 | 0.5795 → 0.5790 | 1.6548 → 1.6534 |
| Worn Steel | 1.0861 → 1.0658 | 3.4226 → 3.3396 | 0.9164 → 0.9093 | 2.8201 → 2.7938 |
| Antique Silver | 1.4060 → 1.3828 | 4.1477 → 4.0774 | 1.1214 → 1.1124 | 3.2828 → 3.2543 |
| Polished metal | 6.5078 → 6.5019 | 19.0132 → 18.9959 | 5.0998 → 5.0968 | 15.2159 → 15.2064 |

The odd-sized wire test measured 0.3024 fixed and 0.5780 adaptive alpha RMS. The deep fin test measured 40.18 mean gap brightness and 253 near-black pixels. Run `cargo test -j 8 an_area_is_clean_once_its_denoised_picture_holds_still -- --ignored` to check the work list on a GPU. The test sorts the live IDs because append order varies.

Two timing runs each alternated four pairs of 1280 × 1280 adaptive exports at a 1,024 cap with Intel denoising. For Gothic Pewter the per-run medians in seconds went from 1.290 to 1.315 and 1.245 to 1.430. For polished metal they went from 1.795 to 1.765 and 2.415 to 2.435. Background load varied, including concurrent builds during the first run. The compact schedule reduces dispatches for sparse passes, but these measurements do not establish an export speedup.

## Progressive Rendered View and physical depth of field

Rendered View uses the full-precision path sums as its working image when Denoise is on. After at least four samples, visible intermediate frames run the three narrowest wavelet scales. The final frame uses all five. The filter never writes back into the path sums. Extra samples between displayed frames skip the image resolve, while every displayed frame resolves alpha before the RGB-only denoiser runs. If a camera or lighting change arrives during an extra batch, the next visible draw starts the new view. Raising the sample target keeps existing sums. Sculpting still falls back to the ordinary viewport.

Physical Lens is opt-in under Effects → Depth of Field and works in Rendered View and path-traced captures. The ordinary viewport retains the existing blur approximation. The physical mode uses the camera's 24 mm frame height and angle of view to determine image distance. It solves the thin-lens equation at the selected focus, holding framing fixed, then samples a uniform nine-blade iris. Orthographic shots use the apparent field angle at the orbit distance. The iris affects blur, leaving exposure under the existing exposure control. Focus on Pivot uses the orbit distance and preserves the manual focus setting for later.

For MCP, enable `rendered_view` with `on` and `denoise` true. Use `wait: false` to continue while the preview refines. The `effects` command accepts `depth_of_field`, `physical_lens`, `focus_pivot`, `focus_distance` and `aperture`. For CLI tests, pass `--look matcap=off,dof,physical_lens,focus_pivot,aperture=2.8` with a path-traced picture.

The isolated bridge test used the Gothic Pewter spine at 896 × 896. Live refinement progressed from 16 to 512 samples and restarted after a camera turn. The finished 512-sample view differed from the previous renderer by one 8-bit level in 28 pixels. After turning, seven pixels differed by one level at 32 samples. On 128-sample stills, raw, denoised, original lens and depth-of-field-off comparisons each matched the preceding build pixel for pixel. A separate 85 mm test checked manual focus, pivot focus, aperture changes and the orthographic view.

Run `python tools/check_render_lens.py target/debug/sculpt.exe` with Pillow and a ray tracing GPU. The deliberately defocused sphere gave 15,399 partially covered pixels at f/1.4 and 2,011 at f/16. Denoising preserved every alpha value.
