#pragma once

#include "barretenberg/ecc/curves/bn254/bn254.hpp"
#include "barretenberg/ecc/curves/grumpkin/grumpkin.hpp"
#include "barretenberg/vm2/common/standard_affine_point.hpp"

namespace bb::avm2 {

using FF = curve::BN254::Group::Fr;
using Fq = curve::BN254::Group::Fq;
using EmbeddedCurvePoint = StandardAffinePoint<curve::Grumpkin::AffineElement>;

} // namespace bb::avm2
