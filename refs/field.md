# Names from the field

`refs/field/names.tsv` holds 4298 names out of 4.5 million (with repeats) that real packages
define or use, and the text that we give for them. The other corpora come from the
tests and fixtures of each compiler. This one has what the compilers write for large
programs.

| Field | Value |
|---|---|
| File | `refs/field/names.tsv` (920385 B, SHA-256 `5bc71969b0734ee820b7e12418c386ea6576949eb7bdd63bdc0780be29cdd8ca`) |
| Columns | scheme, name, expected text, oracle, source |
| Retrieved | 2026-12-27 |
| Content | Names only, read with `nm`, `llvm-nm` and `llvm-readobj --coff-exports`. No code or data of the packages is here, and none of it was run. |

## Choice

Identifiers are masked, so that only the grammar of a name is left. A name was taken
when it has sequences of four characters that the names taken before do not have, the
most for its length first, until the scheme had its number of names. Names of over 230
bytes are left out.

## Oracles

The fourth column names the tool that gives the same text, apart from spaces. GNU's
`c++filt` is 2.44, and LLVM's tools are 19.1.7. For Rust, the types of constants are
left out too. `-` marks a text that no tool confirms: there is no tool for the scheme,
or it reads the name differently or not at all. Such a row keeps the text from
changing unnoticed, and is not evidence that it is right.

| Scheme | Names | Confirmed | By |
|---|---|---|---|
| Ada | 96 | 77 | `c++filt` |
| CppItanium | 900 | 884 | `c++filt`, `llvm-cxxfilt` |
| CppMsvc | 940 | 903 | `llvm-undname` |
| D | 400 | 354 | `c++filt` |
| Delphi | 240 | 0 | - |
| Fortran | 51 | 0 | - |
| Go | 300 | 0 | - |
| Jni | 150 | 0 | - |
| OCaml | 200 | 0 | - |
| ObjC | 120 | 0 | - |
| RustLegacy | 1 | 1 | `c++filt` |
| RustV0 | 400 | 390 | `c++filt` |
| SwiftStable | 500 | 0 | - |

Where the tools differ from us:

- LLVM gives a generic lambda (`auto`) the type of an enclosing template's argument,
  and GNU agrees with us.
- `c++filt` drops the suffixes `.cold` and `.warm` of Rust, and does not read some D
  names with back references into an earlier part, nor most elaboration flags of Ada.
- `llvm-undname` does not read a name with `__imp_`, and gets back references in
  funclets wrong (`refs/cpp.md`).

## Sources

`deb-*` is a package of Debian 13 for amd64, from
`https://deb.debian.org/debian/`. Its licence is in
`https://metadata.ftp-master.debian.org/changelogs/` under the same path. `win-64-*`
and `osx-arm64-*` are packages of `https://conda.anaconda.org/conda-forge/`, with the
start of their SHA-256. `sys-*` and `local-*` are libraries of the machine: Debian 13,
and the Rust 1.100.1 toolchain.

| Source | Names | File | Licence |
|---|---|---|---|
| `deb-appstream-generator` | 112 | `pool/main/a/appstream-generator/appstream-generator_0.9.1-1+b3_amd64.deb` | see its `copyright` |
| `deb-fp-units-db-3.2.2` | 77 | `pool/main/f/fpc/fp-units-db-3.2.2_3.2.2+dfsg-46_amd64.deb` | see its `copyright` |
| `deb-fp-units-fcl-3.2.2` | 54 | `pool/main/f/fpc/fp-units-fcl-3.2.2_3.2.2+dfsg-46_amd64.deb` | see its `copyright` |
| `deb-fp-units-net-3.2.2` | 17 | `pool/main/f/fpc/fp-units-net-3.2.2_3.2.2+dfsg-46_amd64.deb` | see its `copyright` |
| `deb-fp-units-rtl-3.2.2` | 33 | `pool/main/f/fpc/fp-units-rtl-3.2.2_3.2.2+dfsg-46_amd64.deb` | see its `copyright` |
| `deb-lcl-units-4.0` | 59 | `pool/main/l/lazarus/lcl-units-4.0_4.0+dfsg-3+b1_amd64.deb` | see its `copyright` |
| `deb-libabsl-dev` | 7 | `pool/main/a/abseil/libabsl-dev_20240722.0-4_amd64.deb` | see its `copyright` |
| `deb-libadios2-serial-fortran-2.10` | 5 | `pool/main/a/adios2/libadios2-serial-fortran-2.10_2.10.2+dfsg1-2_amd64.deb` | see its `copyright` |
| `deb-libahven-dev` | 8 | `pool/main/a/ahven/libahven-dev_2.8-11_amd64.deb` | see its `copyright` |
| `deb-libangstrom-ocaml-dev` | 1 | `pool/main/o/ocaml-angstrom/libangstrom-ocaml-dev_0.16.1-1+b2_amd64.deb` | see its `copyright` |
| `deb-libbase-ocaml-dev` | 21 | `pool/main/j/janest-base/libbase-ocaml-dev_0.17.1-1+b2_amd64.deb` | see its `copyright` |
| `deb-libbatteries-ocaml-dev` | 29 | `pool/main/o/ocaml-batteries/libbatteries-ocaml-dev_3.9.0-1+b2_amd64.deb` | see its `copyright` |
| `deb-libbin-prot-ocaml-dev` | 3 | `pool/main/b/bin-prot/libbin-prot-ocaml-dev_0.17.0-2+b4_amd64.deb` | see its `copyright` |
| `deb-libboost-log1.83.0` | 3 | `pool/main/b/boost1.83/libboost-log1.83.0_1.83.0-4.2_amd64.deb` | see its `copyright` |
| `deb-libbotan-3-7` | 8 | `pool/main/b/botan3/libbotan-3-7_3.7.1+dfsg-2_amd64.deb` | see its `copyright` |
| `deb-libcapnp-dev` | 32 | `pool/main/c/capnproto/libcapnp-dev_1.1.0-2_amd64.deb` | see its `copyright` |
| `deb-libceres4t64` | 1 | `pool/main/c/ceres-solver/libceres4t64_2.2.0+dfsg-4.1+b2_amd64.deb` | see its `copyright` |
| `deb-libcohttp-ocaml-dev` | 2 | `pool/main/o/ocaml-cohttp/libcohttp-ocaml-dev_5.3.0-1+b23_amd64.deb` | see its `copyright` |
| `deb-libcontainers-ocaml-dev` | 4 | `pool/main/o/ocaml-containers/libcontainers-ocaml-dev_3.15+dfsg-1+b2_amd64.deb` | see its `copyright` |
| `deb-libcoq-core-ocaml-dev` | 94 | `pool/main/c/coq/libcoq-core-ocaml-dev_8.20.1+dfsg-1+b1_amd64.deb` | see its `copyright` |
| `deb-libcrypto++8t64` | 16 | `pool/main/libc/libcrypto++/libcrypto++8t64_8.9.0-2_amd64.deb` | see its `copyright` |
| `deb-libdeal.ii-9.6.2` | 333 | `pool/main/d/deal.ii/libdeal.ii-9.6.2_9.6.2-4_amd64.deb` | see its `copyright` |
| `deb-libdlib19.2` | 3 | `pool/main/d/dlib/libdlib19.2_19.24.6+dfsg-1_amd64.deb` | see its `copyright` |
| `deb-libdolfinx-real0.9` | 1 | `pool/main/f/fenics-dolfinx/libdolfinx-real0.9_0.9.0-7_amd64.deb` | see its `copyright` |
| `deb-libeliom-ocaml-dev` | 35 | `pool/main/e/eliom/libeliom-ocaml-dev_11.1.1-2+b7_amd64.deb` | see its `copyright` |
| `deb-libgdal36` | 30 | `pool/main/g/gdal/libgdal36_3.10.3+dfsg-1_amd64.deb` | see its `copyright` |
| `deb-libgfortran-14-dev` | 2 | `pool/main/g/gcc-14/libgfortran-14-dev_14.2.0-19_amd64.deb` | see its `copyright` |
| `deb-libgnat-14` | 88 | `pool/main/g/gcc-14/libgnat-14_14.2.0-19_amd64.deb` | see its `copyright` |
| `deb-libgnustep-base1.31` | 68 | `pool/main/g/gnustep-base/libgnustep-base1.31_1.31.1-3_amd64.deb` | see its `copyright` |
| `deb-libgnustep-gui0.32` | 52 | `pool/main/g/gnustep-gui/libgnustep-gui0.32_0.32.0-3+b1_amd64.deb` | see its `copyright` |
| `deb-libgo23` | 13 | `pool/main/g/gcc-14/libgo23_14.2.0-19_amd64.deb` | see its `copyright` |
| `deb-libgphobos-14-dev` | 150 | `pool/main/g/gcc-14/libgphobos-14-dev_14.2.0-19_amd64.deb` | see its `copyright` |
| `deb-libgrpc++1.51t64` | 4 | `pool/main/g/grpc/libgrpc++1.51t64_1.51.1-6_amd64.deb` | see its `copyright` |
| `deb-libgrpc29t64` | 8 | `pool/main/g/grpc/libgrpc29t64_1.51.1-6_amd64.deb` | see its `copyright` |
| `deb-libgtkd-3-0` | 120 | `pool/main/g/gtk-d/libgtkd-3-0_3.10.0-4_amd64.deb` | see its `copyright` |
| `deb-libhdf5-fortran-310` | 41 | `pool/main/h/hdf5/libhdf5-fortran-310_1.14.5+repack-3_amd64.deb` | see its `copyright` |
| `deb-libhdf5-jni` | 14 | `pool/main/h/hdf5/libhdf5-jni_1.14.5+repack-3_amd64.deb` | see its `copyright` |
| `deb-libjogl2-jni` | 29 | `pool/main/libj/libjogl2-java/libjogl2-jni_2.5.0+dfsg-3.1_amd64.deb` | see its `copyright` |
| `deb-libkf6kiocore6` | 3 | `pool/main/k/kf6-kio/libkf6kiocore6_6.13.0-6_amd64.deb` | see its `copyright` |
| `deb-liblablgtk3-ocaml-dev` | 7 | `pool/main/l/lablgtk3/liblablgtk3-ocaml-dev_3.1.5-1+b3_amd64.deb` | see its `copyright` |
| `deb-liblwt-ocaml-dev` | 2 | `pool/main/l/lwt/liblwt-ocaml-dev_5.9.1-1+b1_amd64.deb` | see its `copyright` |
| `deb-liblz4-jni` | 1 | `pool/main/l/lz4-java/liblz4-jni_1.8.0-4_amd64.deb` | see its `copyright` |
| `deb-libmenhir-ocaml-dev` | 2 | `pool/main/m/menhir/libmenhir-ocaml-dev_20240715+ds-1+b2_amd64.deb` | see its `copyright` |
| `deb-libmozjs-128-0` | 9 | `pool/main/m/mozjs128/libmozjs-128-0_128.14.0-1~deb13u1_amd64.deb` | see its `copyright` |
| `deb-libnode115` | 41 | `pool/main/n/nodejs/libnode115_20.19.2+dfsg-1+deb13u3_amd64.deb` | see its `copyright` |
| `deb-libogre1.12.10t64` | 31 | `pool/main/o/ogre-1.12/libogre1.12.10t64_1.12.10+dfsg2-6+b3_amd64.deb` | see its `copyright` |
| `deb-libopencv-core410` | 12 | `pool/main/o/opencv/libopencv-core410_4.10.0+dfsg-5_amd64.deb` | see its `copyright` |
| `deb-libopencv410-jni` | 4 | `pool/main/o/opencv/libopencv410-jni_4.10.0+dfsg-5_amd64.deb` | see its `copyright` |
| `deb-libopenjfx-jni` | 37 | `pool/main/o/openjfx/libopenjfx-jni_11.0.11+1-7_amd64.deb` | see its `copyright` |
| `deb-libopenvdb10.0t64` | 9 | `pool/main/o/openvdb/libopenvdb10.0t64_10.0.1-2.3+b1_amd64.deb` | see its `copyright` |
| `deb-libpcl-features1.15` | 9 | `pool/main/p/pcl/libpcl-features1.15_1.15.0+dfsg-2_amd64.deb` | see its `copyright` |
| `deb-libpcl-registration1.15` | 3 | `pool/main/p/pcl/libpcl-registration1.15_1.15.0+dfsg-2_amd64.deb` | see its `copyright` |
| `deb-libpetsc-real3.22` | 3 | `pool/main/p/petsc/libpetsc-real3.22_3.22.5+dfsg1-2+b1_amd64.deb` | see its `copyright` |
| `deb-libphobos2-ldc-shared-dev` | 18 | `pool/main/l/ldc/libphobos2-ldc-shared-dev_1.40.0-5_amd64.deb` | see its `copyright` |
| `deb-libprotobuf-dev` | 2 | `pool/main/p/protobuf/libprotobuf-dev_3.21.12-11+deb13u1_amd64.deb` | see its `copyright` |
| `deb-libqt6core6t64` | 19 | `pool/main/q/qt6-base/libqt6core6t64_6.8.2+dfsg-9+deb13u2_amd64.deb` | see its `copyright` |
| `deb-libqt6qml6` | 2 | `pool/main/q/qt6-declarative/libqt6qml6_6.8.2+dfsg-7_amd64.deb` | see its `copyright` |
| `deb-libqt6widgets6` | 12 | `pool/main/q/qt6-base/libqt6widgets6_6.8.2+dfsg-9+deb13u2_amd64.deb` | see its `copyright` |
| `deb-librocksdb9.10` | 6 | `pool/main/r/rocksdb/librocksdb9.10_9.10.0-1+b1_amd64.deb` | see its `copyright` |
| `deb-libswiftlang` | 516 | `pool/main/s/swiftlang/libswiftlang_6.0.3-2_amd64.deb` | see its `copyright` |
| `deb-libtango10` | 11 | `pool/main/t/tango/libtango10_10.0.2+dfsg1-2+deb13u1_amd64.deb` | see its `copyright` |
| `deb-libtorch2.6` | 30 | `pool/main/p/pytorch/libtorch2.6_2.6.0+dfsg-7_amd64.deb` | see its `copyright` |
| `deb-libtrilinos-teuchos-13.2` | 7 | `pool/main/t/trilinos/libtrilinos-teuchos-13.2_13.2.0-6+b4_amd64.deb` | see its `copyright` |
| `deb-libtrilinos-tpetra-13.2` | 10 | `pool/main/t/trilinos/libtrilinos-tpetra-13.2_13.2.0-6+b4_amd64.deb` | see its `copyright` |
| `deb-libvtk9.3` | 28 | `pool/main/v/vtk9/libvtk9.3_9.3.0+dfsg1-4+b1_amd64.deb` | see its `copyright` |
| `deb-libwebkit2gtk-4.1-0` | 5 | `pool/main/w/webkit2gtk/libwebkit2gtk-4.1-0_2.52.6-1~deb13u1_amd64.deb` | see its `copyright` |
| `deb-libxerial-sqlite-jdbc-jni` | 1 | `pool/main/x/xerial-sqlite-jdbc/libxerial-sqlite-jdbc-jni_3.46.1.3+dfsg-1_amd64.deb` | see its `copyright` |
| `deb-libz3-jni` | 13 | `pool/main/z/z3/libz3-jni_4.13.3-1_amd64.deb` | see its `copyright` |
| `deb-rclone` | 282 | `pool/main/r/rclone/rclone_1.60.1+dfsg-4_amd64.deb` | see its `copyright` |
| `deb-tilix` | 1 | `pool/main/t/tilix/tilix_1.9.6-3_amd64.deb` | see its `copyright` |
| `local-rust-1.100.1` | 400 | installed library | MIT OR Apache-2.0 |
| `osx-arm64-libabseil-20260526.0-cxx17_h08226d7_4` | 9 | `osx-arm64/libabseil-20260526.0-cxx17_h08226d7_4.conda` (`688c432a55894a47`) | Apache-2.0 |
| `osx-arm64-libarrow-26.0.1-hdf7165d_15_cpu` | 27 | `osx-arm64/libarrow-26.0.1-hdf7165d_15_cpu.conda` (`c262b26b494d2ff2`) | Apache-2.0 |
| `osx-arm64-libcxx-22.1.8-h55c6f16_1` | 9 | `osx-arm64/libcxx-22.1.8-h55c6f16_1.conda` (`03966d2a3b8e3144`) | Apache-2.0 WITH LLVM-exception |
| `osx-arm64-libprotobuf-7.37.1-hc99ffff_0` | 15 | `osx-arm64/libprotobuf-7.37.1-hc99ffff_0.conda` (`78d054d54437d5ab`) | BSD-3-Clause |
| `osx-arm64-poco-1.15.4-h1d3eeee_0` | 12 | `osx-arm64/poco-1.15.4-h1d3eeee_0.conda` (`4bf39a31c70b3fad`) | BSL-1.0 |
| `sys-archives` | 74 | installed library | see its `copyright` |
| `sys-libLLVM.so.19.1` | 20 | installed library | see its `copyright` |
| `sys-libapt-pkg.so.7.0.0` | 4 | installed library | see its `copyright` |
| `sys-libclang-cpp.so.19.1` | 13 | installed library | see its `copyright` |
| `win-64-assimp-6.0.6-h0fc915f_0` | 6 | `win-64/assimp-6.0.6-h0fc915f_0.conda` (`b0529081076d5f47`) | BSD-3-Clause |
| `win-64-bullet-cpp-3.25-he7359fe_6` | 160 | `win-64/bullet-cpp-3.25-he7359fe_6.conda` (`2b3d104e62e4e1d9`) | Zlib |
| `win-64-cryptopp-8.9.0-h63175ca_1` | 132 | `win-64/cryptopp-8.9.0-h63175ca_1.conda` (`e85a93eb1a52ab63`) | BSL-1.0 |
| `win-64-fmt-12.2.1-h1ced75a_0` | 1 | `win-64/fmt-12.2.1-h1ced75a_0.conda` (`a4be1f3adeb0669e`) | MIT |
| `win-64-glog-0.7.1-hc749ac1_2` | 2 | `win-64/glog-0.7.1-hc749ac1_2.conda` (`06be15935fbefc90`) | BSD-3-Clause |
| `win-64-icu-79.1-h5112557_0` | 62 | `win-64/icu-79.1-h5112557_0.conda` (`f5ffc5548ff51e7f`) | MIT |
| `win-64-libabseil-20260526.0-cxx17_h45f70d9_4` | 26 | `win-64/libabseil-20260526.0-cxx17_h45f70d9_4.conda` (`d3f36663d09bd25f`) | Apache-2.0 |
| `win-64-libarrow-26.0.1-haadf04d_15_cpu` | 4 | `win-64/libarrow-26.0.1-haadf04d_15_cpu.conda` (`8ecd4f273a59201e`) | Apache-2.0 |
| `win-64-libboost-1.93.0-h1fe4b00_1` | 7 | `win-64/libboost-1.93.0-h1fe4b00_1.conda` (`fa2af4df4da7b9b7`) | BSL-1.0 |
| `win-64-libgrpc-1.85.5-hcb9a861_0` | 31 | `win-64/libgrpc-1.85.5-hcb9a861_0.conda` (`23d1550c93d08f26`) | Apache-2.0 |
| `win-64-libopencv-5.1.0-qt6_py315h4f0ec49_601` | 141 | `win-64/libopencv-5.1.0-qt6_py315h4f0ec49_601.conda` (`915f0f2825cff90b`) | Apache-2.0 |
| `win-64-libprotobuf-static-7.37.1-h7842951_0` | 38 | `win-64/libprotobuf-static-7.37.1-h7842951_0.conda` (`47ce5e7ce2bf231a`) | BSD-3-Clause |
| `win-arm64-libprotobuf-static-7.37.1-hd7b4f6d_0` | 2 | `win-arm64/libprotobuf-static-7.37.1-hd7b4f6d_0.conda` (`b2c29e2e840810c1`) | BSD-3-Clause |
| `win-64-libprotobuf-7.37.1-h7842951_0` | 32 | `win-64/libprotobuf-7.37.1-h7842951_0.conda` (`a9c23f7bf6ba3592`) | BSD-3-Clause |
| `win-64-occt-8.0.2-all_h7f0b7e0_201` | 72 | `win-64/occt-8.0.2-all_h7f0b7e0_201.conda` (`1e2a267566a893a9`) | LGPL-2.1-only |
| `win-64-ogre-14.6.3-np2h4331ed2_0` | 71 | `win-64/ogre-14.6.3-np2h4331ed2_0.conda` (`c968987563720bb5`) | MIT |
| `win-64-openexr-3.5.5-h455ad1b_2` | 3 | `win-64/openexr-3.5.5-h455ad1b_2.conda` (`f140f58a8ed15db0`) | BSD-3-Clause |
| `win-64-pcl-1.15.1-headless_hdfad353_17` | 36 | `win-64/pcl-1.15.1-headless_hdfad353_17.conda` (`125ebecbde7bd592`) | BSD-3-Clause |
| `win-64-poco-1.15.4-h53ab7aa_0` | 87 | `win-64/poco-1.15.4-h53ab7aa_0.conda` (`170d8a6461b0fa42`) | BSL-1.0 |
| `win-64-re2-2026.12.08-h8e64e38_0` | 8 | `win-64/re2-2026.12.08-h8e64e38_0.conda` (`fe26bc26357e238d`) | BSD-3-Clause |
| `win-64-spdlog-1.17.0-hd227c35_2` | 1 | `win-64/spdlog-1.17.0-hd227c35_2.conda` (`bd14e9166389be0c`) | MIT |
| `win-64-tbb-2023.2.0-hdd624b6_0` | 1 | `win-64/tbb-2023.2.0-hdd624b6_0.conda` (`9942aa1c88b82375`) | Apache-2.0 |
| `win-64-vtk-base-9.7.2-py314h4259c6b_4` | 79 | `win-64/vtk-base-9.7.2-py314h4259c6b_4.conda` (`a00b55df33f02ff5`) | BSD-3-Clause |
