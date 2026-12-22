Copy of `vst3-host` 0.12.0 (MIT) with changes by Nova:

- `ControlLink` reads, formats and writes parameters and saves the state without the `Plugin`:
  the interface never takes the lock that the audio thread needs.
- `Plugin::set_song_context`: start of the bar and loop in the `ProcessContext`.
- `Plugin::take_waiting_messages`: tells, without a lock, that `service_host_requests` has messages to deliver.
- A controller that refuses the initial component state no longer prevents loading, and an empty component state that is refused no longer fails a restore.
- The queues of the input parameters are allocated when the plug-in starts: automation allocates nothing on the audio thread.
