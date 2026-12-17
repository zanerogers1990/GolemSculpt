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

## Next experiments

1. **Floor reflections.** The current floor perturbs a mirror ray within a disc. An independent prototype samples visible GGX normals instead. The reflection spreads away from the feet of the piece, with more visible noise. Keep this optional until the roughness range and denoising have been tested on the user's models. The speed measurements above use the current floor.
2. **Final quality.** Compare 64, 128 and 256 samples against a high-sample reference on a painted sculpt and a short turntable. Inspect fine scratches, thin highlights, contact shadows and flicker, with and without denoising. This checks whether the saved time buys visible detail.
