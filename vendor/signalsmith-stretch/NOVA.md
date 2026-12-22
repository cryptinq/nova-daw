Copy of `signalsmith-stretch` 0.1.3 (MIT) with changes by Nova:

- Bindings written by hand instead of `bindgen`: building needs no `libclang`.
- `Stretch::new` takes the split computation (the work of a block is spread over its interval) and a
  seed: the same input always gives the same output.
- No shortcut for silence, whose result depended on the size of the blocks.
- `set_formant_base` sets the base frequency; it set the shift.
- Planar buffers.
- Only the headers that are compiled are kept.
