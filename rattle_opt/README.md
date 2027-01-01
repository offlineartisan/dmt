# Time-major byte row mapping

Both models copy a column from a 64 by 64 byte tile into a row and preserve the destination tail. The column index ranges from 0 to 63 and the length from 0 to 64. The models cover the index mapping. They do not model compiler unrolling, larger element types or the complete transpose.

AI agents wrote these separate x86-64 Linux Rattle models and proofs. The proofs do not cover the native patch or the linked shared library.

Use x86-64 Linux with AVX2 and Bazel 9.3.1. Put [Rattlecage](https://github.com/offlineartisan/rattlecage/tree/d285cdd4c5231128eba8f32f5b53975c2ab8dfca) in a sibling directory named `rattlecage`. Follow its [toolchain instructions](https://github.com/offlineartisan/rattlecage/blob/d285cdd4c5231128eba8f32f5b53975c2ab8dfca/README.md#building-the-toolchain). The build checks the proofs. The tests exercise examples.

```sh
cd rattle_opt
bazel build //tile:dmt_tile
bazel test //tile:dmt_tile_test
```
