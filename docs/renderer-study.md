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

## Next experiments

1. **Floor reflections.** The current floor perturbs a mirror ray within a disc. An independent prototype samples visible GGX normals instead. The reflection spreads away from the feet of the piece, with more visible noise. Keep this optional until the roughness range and denoising have been tested on the user's models. The speed measurements above use the current floor.
2. **Final quality.** Compare 64, 128 and 256 samples against a high-sample reference on a painted sculpt and a short turntable. Inspect fine scratches, thin highlights, contact shadows and flicker, with and without denoising. This checks whether the saved time buys visible detail.
