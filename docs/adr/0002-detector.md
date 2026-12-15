# 0002  Isolate device access and local model loading

Accepted for Phase 1 diagnostics. The native feature enables Windows Media
Foundation via nokhwa. Decode MJPEG with image to avoid a native mozjpeg
build dependency. A capture thread owns the device. A single replaceable slot
and bounded wake channel keep inference from building up a video backlog.
The probe consumes on its own calling thread. Production monitoring and
watchdogs remain separate work.

The first manifest entry now pins YuNet, superseding the empty scaffold
manifest. The development probe takes explicit runtime and model paths.
Check the bounded model bytes against the compiled manifest and construct a
single CPU session from those same bytes. Keep the reference run opt-in so
normal tests require no runtime, models or devices. Before shipping, pin and
verify packaged runtime assets and complete licensing review.
