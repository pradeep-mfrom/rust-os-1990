# COSMIC's window motion is fixed in its code. This gives it Omarchy's: windows
# glide to their place in 0.3 s, fast at first and settling softly, and a new one
# grows in from 87 %. The numbers are Omarchy 4.6's own
# (default/hypr/looknfeel.lua there). The second change makes frosted glass look
# like glass: richer colours behind it, and light along its edge.
final: prev: {
  cosmic-comp = prev.cosmic-comp.overrideAttrs (old: {
    patches = (old.patches or [ ]) ++ [ ./windows.patch ../look/glass.patch ];
    # The usual whole-program optimisation takes far more time and memory, which
    # matters because each Mac compiles this itself after an update.
    env = (old.env or { }) // { CARGO_PROFILE_RELEASE_LTO = "thin"; };
  });
}
