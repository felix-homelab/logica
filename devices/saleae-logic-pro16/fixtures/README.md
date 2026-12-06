# Fixtures

`descriptors-2026-12-05.txt` is our own descriptor probe of the connected Logic Pro 16 on
2026-12-05: the 18-byte device descriptor and the active configuration descriptor, as the device
returned them, plus the four string descriptors as text.

`config-writes-2026-12-05.txt` holds six 33-byte configuration writes captured from the vendor
app's USB traffic on 2026-12-05, three settings in two app sessions. They are our own capture; the
protocol crate's tests undo the word chain and pin the rate bytes and the constant word.

`config-writes-one-channel-2026-12-05.txt` is the same write for the preset with one digital
channel (D0) and no analog channels. Its plaintext differs from the mixed settings above in the
rate words, and it carries the channel count in its header.

Both contain no vendor payload, no firmware and no bitstream. The protocol crate's tests carry
the descriptor bytes and fail if the two drift apart. The 410 bitstream chunks the app uploads are
vendor data: they stay outside the repository.

Keep full captures and anything a vendor binary produced out of the repository
([clean-room rule](../../../docs/development/clean-room.md)).
