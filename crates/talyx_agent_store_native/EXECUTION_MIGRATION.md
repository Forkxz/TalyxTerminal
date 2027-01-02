# Remaining native Agent execution boundary

This is the next functional migration boundary, not a performance plan or a
claim that the Python engine has been replaced. The native durable records
already retain original identity, approval state, queued-wake, request usage,
child record and event semantics under the original transaction owner.

## Native coordinator, original capability authority

Start by moving the conversation's engine coordination state, not provider SDK
transport or the Host security boundary. Represent a session as explicit
conversation, workspace, turn and graph generation with one outstanding
logical model request, checkpoint, tool proposal, usage receipt, or interrupt
identified by exact original durable IDs. Keep the original Host and Agent
authorization/approval logic authoritative. Native state cannot manufacture a
tool authorization, grant new permissions, choose an arbitrary credential or
dispatch a capability. Provider SDK/DeepAgents/LangGraph are the initial
compatibility adapters. They must receive only the same original inputs and
return structured outcome receipts under their original scope. No second
checkpoint or event writer, no speculative success, no automatic retry when a
transport result is ambiguous.

The implementation should first move a complete selected ordinary chat
lifecycle (queued -> running -> response/error/interrupt -> terminal),
then child/business continuity and Bot wake coordination with the same
durable/Host lifecycle. For every domain boundary, preserve cancellation,
current generation, original usage attribution, original authorization
scope, one-time consumptions, pause/expiry/restart and explicit failure
receipts. Keep both native and original paths available in disposable
qualification, one selected owner per run, no dual execution/writes or
silent fallback. Original provider compatibility remains until separately
migrated and verified per provider; do not change transport credentials,
provider endpoints or defaults merely to lower the line count.

## Qualification
Use scripted synthetic provider messages, synthetic checkpoint/interrupt
receipts and a mock capability authority which records accepted/refused
sentinels but performs no external action. Verify exact original output
cards, event order, terminal records, usage IDs, approval scope/version,
state recovery, checkpoint ownership, cancellation and ambiguous receipts.
Start no actual provider, tools, external service, live market action or
user-owned data in migration tests. Any future real provider qualification
requires separate explicit scope and credentials through the original
authority; do not put secret bytes in native requests/logs/save artifacts.
Actual Shell mounting and original worker process integration follows the
module's existing independent public protocol. Market remains untouched.
No performance microbenchmarks are a gate for these functional slices.
