# The firmware package the app carries

A file `logica-dla32-X.Y.Z.fw` in this folder is packed into the app and offered to a person whose
DLA-32 Plus runs other firmware ([the package](../../../devices/fnirsi-dla/docs/package.md),
[ADR 0019](../../../docs/adr/0019-standalone-start-and-updates.md)). The app takes the model and
the version from the file's name. With no file here, or more than one, the app carries none and
says so.

**No package is committed; git ignores `*.fw` here.** The release workflow is to put the file here
before `npm run package` (#240, slice 9b); it does not exist yet. An app built from the source
looks here too.
