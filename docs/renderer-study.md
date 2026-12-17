# Path tracing study, 17 December 2026

The speed change is confined to the path tracer. It leaves the scene format, material settings, sculpting viewport and sample count alone. The baseline was commit `ccd8439`. The main checkout's in-progress detail volume and material edits were outside this experiment.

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

## Next experiments

1. **First picture.** Separate pipeline creation, acceleration structure preparation and time to the first visible sample. Try warming the active finish during idle time and measure the effect on sculpting latency. Keep a cap on variants, especially with paint, glows and fog.
2. **Floor reflections.** The current floor perturbs a mirror ray within a disc. An independent prototype samples visible GGX normals instead. The reflection spreads away from the feet of the piece, with more visible noise. Keep this optional until the roughness range and denoising have been tested on the user's models. The speed measurements above use the current floor.
3. **Local lighting.** My Lights currently uses distant discs or softboxes at studio distances. A small movable area light close to a sculpt would let an artist rake light across tool marks and make the falloff visible inside cavities. Test a single local light before extending every light type.
4. **Final quality.** Compare 64, 128 and 256 samples against a high-sample reference on a painted sculpt and a short turntable. Inspect fine scratches, thin highlights, contact shadows and flicker, with and without denoising. This checks whether the saved time buys visible detail.
