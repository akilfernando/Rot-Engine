# Tony McMapface reference fixture

The DDS LUT and HLSL are unmodified files from the Tony McMapface
repository at `0f249d366c9e960aa9828818786a6d5900fd85d9`. The author
offers the contribution under MIT or Apache-2.0. This copy uses the
[MIT license](LICENSE-MIT) and includes no upstream example imagery.
[Upstream terms](https://github.com/h3r2tic/tony-mc-mapface/blob/0f249d366c9e960aa9828818786a6d5900fd85d9/README.md#license)

| Upstream file | SHA-256 |
| --- | --- |
| [tony_mc_mapface.dds](tony_mc_mapface.dds) | `a492a9f4dd981e05ff5f1edbf6775ac26b8c8bbeaaecc8b48207873bf46dbdf0` |
| [tony_mc_mapface.hlsl](tony_mc_mapface.hlsl) | `901604677fd9cfb5d1eb54deec98f1dbc1cbe84cd050fbf6a147f332d32a147e` |

The GPU study uses the DDS payload directly as a 48³ RGB9E5 3D texture.
The test-only WGSL translation matches HLSL axes with R → x, G → y,
B → z and R fastest in the payload.
