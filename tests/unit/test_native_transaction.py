from dataclasses import replace

import pytest

from host.native_journal import Image, Journal, JournalConflict
from host.native_transaction import decide, identity
from test_native_journal import intent


@pytest.mark.parametrize("phase", ("prepared", "database", "snapshot"))
def test_matching_image_is_not_authorship(intent, phase):
    j = Journal(intent, phase)
    assert decide(j, None, intent.after) == "conflict"
    assert decide(j, None, Image(intent.before.snapshot, intent.after.rows)) == "conflict"
    assert decide(j, None, intent.before) == ("abort-unapplied" if phase == "prepared" else "conflict")


@pytest.mark.parametrize("phase,snapshot", [("prepared","before"),("database","before"),
                                            ("database","after"),("snapshot","after")])
def test_pending_receipt_coupled_to_after_rows(intent, phase, snapshot):
    j = Journal(intent, phase)
    current = Image(getattr(intent, snapshot).snapshot, intent.after.rows)
    correct = identity(intent)
    assert decide(j, correct, current) == "compensate-database"
    assert decide(j, correct, Image(current.snapshot, intent.before.rows)) == "conflict"
    for broken in (replace(correct, transaction="0"*32), replace(correct, intent_hash="0"*64),
                   replace(correct, owner="0"*32), replace(correct, workspace="other"),
                   replace(correct, phase="committed")):
        assert decide(j, broken, current) == "conflict"


def test_impossible_order_refused(intent):
    receipt = identity(intent)
    assert decide(Journal(intent,"prepared"), receipt, intent.after) == "conflict"
    assert decide(Journal(intent,"snapshot"), receipt, Image(intent.before.snapshot,intent.after.rows)) == "conflict"


@pytest.mark.parametrize("phase,snapshot", [("prepared","before"),("database","before"),
                                            ("database","after"),("snapshot","before"),("snapshot","after")])
def test_aborted_receipt_is_atomic_with_before_rows(intent, phase, snapshot):
    j = Journal(intent, phase)
    current = Image(getattr(intent, snapshot).snapshot, intent.before.rows)
    receipt = identity(intent,"aborted")
    assert decide(j, receipt, current) == "finish-abort"
    assert decide(j, receipt, Image(current.snapshot,intent.after.rows)) == "conflict"


def test_terminal_decision_requires_actual_receipt(intent):
    committed = Journal(intent,"committed")
    assert decide(committed,None,intent.after) == "conflict"
    assert decide(committed,identity(intent),intent.after) == "finalize-commit"
    assert decide(committed,identity(intent,"committed"),intent.after) == "retain-commit"
    assert decide(committed,identity(intent,"aborted"),intent.after) == "conflict"
    assert decide(committed,identity(intent,"committed"),intent.before) == "conflict"
    aborted = Journal(intent,"aborted")
    assert decide(aborted,None,intent.before) == "conflict"
    assert decide(aborted,identity(intent,"aborted"),intent.before) == "retain-abort"
    assert decide(aborted,identity(intent,"aborted"),intent.after) == "conflict"


def test_newer_or_unrecognized_values_never_compensated(intent):
    receipt=identity(intent)
    journal=Journal(intent,"database")
    assert decide(journal,receipt,Image(b"newer ordinary snapshot",intent.after.rows)) == "conflict"
    assert decide(journal,receipt,Image(intent.after.snapshot,())) == "conflict"


def test_unvalidated_intent_cannot_classify_as_no_effect(intent):
    bad=replace(intent,workspace="other")
    with pytest.raises(JournalConflict):
        decide(Journal(bad,"prepared"),None,intent.before)
