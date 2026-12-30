# Provenance

OZtapM-Rust is a Rust port of OZtapM's osu!mania gameplay engine, targeting osu!lazer parity.
The C# OZtapM project is the source of truth and is left untouched.

## Creator

Evo2920 created the project. Evo2920 set the requirements and scope, supplied the
reference material (`osu-source.zip` — the osu!lazer source tree — plus skins, map
packs and comparison screenshots), reported bugs and layout issues, ran the builds,
and play-tested each change on real hardware. Evo2920 also designed the menu logo.

## Implementation

The Rust code was written with AI assistance under Evo2920's direction:
DeepSeek ported the engine and the client, and Claude handled later fixes and
features. Evo2920 reviewed the visible results and accepted or rejected each
change; the source code itself was not hand-written by Evo2920.

The reference claims in the README are based on the supplied lazer source and on
comparing output against the C# implementation (hit windows, rounding, the main
score formula). Full lazer parity across every ruleset has not been independently
established.

`osu! Skin Studio` was supplied as an executable and used as a behavioural
reference for mania HUD/preview layout and coordinates, not as source code.
