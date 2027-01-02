# ADR 0026: The trigger is looked for by the analyser or by Logica, and the person chooses

Status: accepted (issue #508)

Amends [ADR 0018](0018-bounded-live-capture.md) (ring captures) and
[ADR 0024](0024-the-intake-owns-a-running-captures-store.md) (the intake).

## Context

An analyser's own trigger sends nothing before it fires, so a stream keeps only what the analyser
holds back: 32 samples with Logica's firmware for the DLA, nothing with FNIRSI's. Some analysers have
no trigger. People want seconds before it.

One core of an Apple M5 finds a trigger in the capture store at least 7 times as fast as the samples
come, in every top mode of the DLA-32 Plus, and at least 1.5 times as fast with storing them (#508).

## Decision

- A trigger has a kind. **Hardware:** the device looks for it. **Software:** the device streams, and
  the engine looks for it and keeps the newest part. Hardware is the default where the device has it,
  software where it has none.
- **Logica never changes the kind by itself.** Where one kind cannot do what was asked, the start or
  the configuration is refused with the reason, and with the offer of the other kind if that can.
- **One rule in `core` defines what fires**, for both kinds and every device. A device's own rule is
  tested against it.
- The software search runs on the intake's thread, on the store, and alone says what may be dropped.
- **The length counts from the trigger** when a time before it is asked for, and always with the
  software trigger. A trigger that fires before that time has passed starts the capture at once, and
  the capture says how much it kept.
- Waiting has no limit but the capture guard's.
- Sample numbers stay those since the start of the stream.
- Losses while waiting are counted and shown.
- In a capture of several devices the software trigger is on the channels of the first one, and no
  other device has a trigger.

Steps 5 and 6 of the plan in #508 (this API, then what the capture says of its trigger) come one after
the other: until the second is in, the kept part shows only in `firstSample` and the trigger. A time
before the analyser's own trigger of more than it keeps today is refused until its memory holds it
back (#509).

## Alternatives

- Only hardware: no analyser without a trigger, and seconds at most on a busy signal.
- Only software: a loss on the way can hide the trigger, and the link and a core are busy all the
  time.
- Choosing for the person: the same setting would behave differently from one capture to the next.
- Searching the packed stream in the driver: too slow on plain blocks, and for one device only.

## Consequences

- Every analyser that streams gets 16 levels and a part before the trigger.
- Two paths have to give the same sample, which the tests pin.
- They do not look at the same samples. The analyser may see inputs that are not recorded and misses
  none; Logica sees the recorded ones only and not what was lost on the way.
- A capture that waits for a software trigger keeps the link and the disk as busy as any stream, and
  its start takes the place of `keep`: only one rule can say what is dropped.
- Kinds of level that only software can do may follow. `triggerKinds` lists what each kind knows, and
  clients leave out names they do not know.
- The command API only gains optional fields, and `.lacap` does not change.
