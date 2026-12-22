Copy of `vst3-host` 0.12.0 (MIT) with changes by Nova:

- `ControlLink` reads, formats and writes parameters and saves the state without the `Plugin`:
  the interface never takes the lock that the audio thread needs.
- `Plugin::set_song_context`: start of the bar and loop in the `ProcessContext`.
