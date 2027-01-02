"""Differential tests for the actual native Quant rank/correlation backend.

Never a timing benchmark. Preserve original NaN-only pair mask, average
ties, infinities, strided/broadcast fallback, and original RankBasis metadata.
"""
from __future__ import annotations

import numpy as np
import pytest

from modules.quant.native import metrics as M
from modules.quant.native.rank_core import ABI_VERSION, source_hash

pytestmark = pytest.mark.skipif(M.rank_backend() != "rust", reason="build original Quant native rank extension first")


def same(a, b):
    np.testing.assert_array_equal(a, b)


def test_exact_abi_and_source():
    assert M._rank_core.abi_version() == ABI_VERSION
    assert M._rank_core.source_hash() == source_hash()
    assert M.rank_backend() == "rust"


@pytest.mark.parametrize("shape", [(0, 4), (4, 0), (1, 1), (4, 4), (5, 7), (7, 8),
                                  (8, 9), (8, 127), (9, 128), (9, 129), (11, 257)])
def test_rank_rows_native_and_original(shape):
    rng = np.random.default_rng(29)
    x = rng.integers(-5, 6, size=shape).astype(float)
    if x.size:
        x.ravel()[::7] = np.nan
        x.ravel()[::13] = np.inf
        x.ravel()[::17] = -np.inf
        x.ravel()[::19] = -0.
    for a in (x, x.T, x[:, ::-1], np.asfortranarray(x)):
        same(M.rank_rows(a), M._python_rank_rows(a))


@pytest.mark.parametrize("shape", [(0, 4), (4, 0), (4, 7), (7, 8), (8, 9),
                                  (8, 127), (9, 128), (9, 129), (11, 257)])
def test_rank_basis_metadata_and_subset_exact(shape):
    rng = np.random.default_rng(414)
    x = rng.integers(-8, 8, size=shape).astype(float)
    if x.size:
        x.ravel()[::7] = np.nan
        x.ravel()[::11] = np.inf
    for arr in (x, x[:, ::-1], np.asfortranarray(x)):
        basis = M.RankBasis(arr)
        orig = M._NumpyRankBasis(arr)
        assert basis._native and basis.shape == orig.shape
        same(basis.order, orig.order)
        if orig.before is None:
            assert basis.before is None and basis.end is None
        else:
            same(basis.before, orig.before)
            same(basis.end, orig.end)
        for mask in (rng.random(arr.shape) > 0.27, ~np.isnan(arr), np.zeros(arr.shape, bool),
                     np.ones(arr.shape, bool)):
            same(basis.ranks(mask), orig.ranks(mask))
            same(basis.ranks(mask.ravel()), orig.ranks(mask.ravel()))


@pytest.mark.parametrize("shape", [(0, 4), (4, 0), (4, 2), (4, 7), (7, 8), (8, 9),
                                  (8, 127), (9, 128), (9, 129), (11, 257), (5, 1025)])
def test_rank_and_pearson_native_original(shape):
    rng=np.random.default_rng(77)
    a=rng.normal(size=shape)
    b=rng.normal(size=shape)
    if a.size:
        a.ravel()[::11]=np.nan
        b.ravel()[::17]=np.nan
        a.ravel()[::23]=np.inf
        b.ravel()[::29]=-np.inf
    for minimum in (0, 1, 3, 10, 1000):
        with np.errstate(all="ignore"):
            same(M.row_correlation(a,b,minimum),M._python_row_correlation(a,b,minimum))
            same(M.rank_correlation(a,b,minimum),M._python_rank_correlation(a,b,minimum))
            basis_a, basis_b = M.RankBasis(a), M.RankBasis(b)
            orig_a, orig_b = M._NumpyRankBasis(a),M._NumpyRankBasis(b)
            both=~np.isnan(a)&~np.isnan(b)
            same(M.rank_correlation_on(a,basis_a,b,basis_b,minimum),
                 M._python_row_correlation(orig_a.ranks(both),orig_b.ranks(both),minimum))


def test_ties_constant_and_strided_broadcast_compatible():
    a=np.array([[1.,2.,2.,np.nan],[3.,3.,3.,3.],[np.inf,-np.inf,0.,-0.]])
    b=np.array([[3.,1.,1.,4.],[0.,1.,2.,3.],[-np.inf,np.inf,0.,-0.]])
    with np.errstate(all="ignore"):
        for x,y in ((a,b),(a[:,::-1],b[:,::-1]),(a.T,b.T),
                    (a,np.array([[1.,3.,2.,4.]]))):
            same(M.rank_correlation(x,y), M._python_rank_correlation(x,y))
            same(M.row_correlation(x,y), M._python_row_correlation(x,y))
