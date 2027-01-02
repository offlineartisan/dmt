# Time-major byte row mapping

Both models copy a column from a 64 by 64 byte tile into a row and preserve the destination tail. The column index ranges from 0 to 63 and the length from 0 to 64. The models cover the index mapping. They do not model compiler unrolling, larger element types or the complete transpose.

AI agents wrote these separate x86-64 Linux Rattle models and proofs. The proofs do not cover the native patch or the linked shared library.

Use x86-64 Linux with AVX2 and Bazel 9.3.1. Put [Rattlecage](https://github.com/offlineartisan/rattlecage/tree/3225c5de77a8f5fb70d40fee70f8457b60d583ff) in a sibling directory named `rattlecage`. Follow its [toolchain instructions](https://github.com/offlineartisan/rattlecage/blob/3225c5de77a8f5fb70d40fee70f8457b60d583ff/README.md#building-the-toolchain). The build checks the proofs. The tests exercise examples.

```sh
cd rattle_opt
bazel build //tile:dmt_tile
bazel test //tile:dmt_tile_test
```
