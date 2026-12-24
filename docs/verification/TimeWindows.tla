----------------------------- MODULE TimeWindows -----------------------------
(***************************************************************************)
(* How several threads run the time windows of `simulation.threads`:       *)
(* crates/peersim-core/src/engine/team.rs, and `work` and                  *)
(* `NodeLane::run_until` in windows.rs. How many threads to use depends on *)
(* the clock, so here any window can be the last of a team. One thread     *)
(* that runs all parts is a special case of the order of the steps.        *)
(* To check it, run in this directory:                                     *)
(*                                                                         *)
(*   docker run --rm -v "$PWD:/model:ro" -w /tmp eclipse-temurin:21-jdk    *)
(*     sh -c 'cp /model/* . && curl -fsSLO https://github.com/tlaplus/     *)
(*     tlaplus/releases/download/v1.7.4/tla2tools.jar && java -cp          *)
(*     tla2tools.jar tlc2.TLC -workers auto TimeWindows'                   *)
(*                                                                         *)
(* as one line, without the break in the URL. This checks two threads.     *)
(* With `-config Three.cfg` before the last word it checks three, with     *)
(* shorter scripts, and with `-config Termination.cfg` that every run ends.*)
(* None must find an error. With `Window = 3` in TimeWindows.cfg, longer   *)
(* than the smallest delay, `NoLateMessage` must fail.                     *)
(*                                                                         *)
(* What the first `Acts` events of each node do is chosen in advance, in   *)
(* `script`. So every order of the threads has to give what `Sequential`   *)
(* gives, which runs one event at a time.                                  *)
(***************************************************************************)
EXTENDS Integers, FiniteSets, Sequences

CONSTANTS
    Nodes,      \* 1..n
    Threads,    \* 1..n
    Acts,
    Window,     \* the length of a window
    MinDelay,   \* the smallest delay of a message to another node
    MaxDelay,
    End,        \* events from this time on are dropped
    ControlTimes

VARIABLES
    script,     \* what each node does at its events
    control,    \* the time of the control, and whether it stops the run
    phase,      \* what the main thread does between the windows
    limit,      \* the time of the next control, or the end
    pending,    \* whether the control has yet to run
    owner,      \* the part of each node; part t is run by thread t
    calendar,   \* by part: the events that are due
    logs,       \* by node: the keys of the events that have run
    seen,       \* what the control has seen of the logs
    failure,    \* by part: the smallest key of an event that failed
    pc, side, now, box,     \* by thread; `box` counts mailboxes
    round,      \* by thread: the round in which it has arrived
    out,        \* by thread and part: messages not yet posted
    mail,       \* by side, part and thread
    team,       \* the state behind the mutex
    ranTo       \* by part: all earlier events have run

threadVars == <<pc, side, now, box, round, out, mail, team, ranTo>>
vars == <<script, control, phase, limit, pending, owner, calendar, logs, seen,
          failure, threadVars>>

Never == 1000
NoKey == <<Never, 0>>
Min(S) == CHOOSE x \in S : \A y \in S : x <= y
Before(a, b) == a[1] < b[1] \/ (a[1] = b[1] /\ a[2] < b[2])
First(events) == CHOOSE e \in events : \A f \in events \ {e} : Before(e.key, f.key)
SmallestKey(keys) == CHOOSE k \in keys : \A l \in keys \ {k} : Before(k, l)

(* A node can send itself an event that is due at once, like a timer. *)
Actions(n) ==
    {[kind |-> "send", to |-> m, delay |-> d] : m \in Nodes \ {n}, d \in MinDelay..MaxDelay}
        \cup {[kind |-> "send", to |-> n, delay |-> d] : d \in {0, MaxDelay}}
        \cup {[kind |-> "none"], [kind |-> "fail"]}

(* The action of a node that has run `count` events before. *)
Action(n, count) == IF count < Acts THEN script[n][count + 1] ELSE [kind |-> "none"]

(* The keys of messages are unique, like those of the simulator. *)
Sent(e, action, count) ==
    IF action.kind = "send" /\ e.key[1] + action.delay < End
    THEN {[node |-> action.to, key |-> <<e.key[1] + action.delay, 10 * e.node + count + 1>>]}
    ELSE {}

StartEvents == {[node |-> n, key |-> <<(n - 1) % 2, n>>] : n \in Nodes}
ControlEvent == [node |-> 1, key |-> <<control.at, 9>>]

-----------------------------------------------------------------------------
(* One event at a time *)

RECURSIVE Sequential(_)
Sequential(s) ==
    IF s.pending /\ (\A e \in s.queue : control.at <= e.key[1])
    THEN IF control.stops
         THEN [s EXCEPT !.seen = s.logs]
         ELSE Sequential([s EXCEPT !.pending = FALSE, !.seen = s.logs,
                                   !.queue = @ \cup {ControlEvent}])
    ELSE IF s.queue = {} THEN s
    ELSE LET e == First(s.queue)
             count == Len(s.logs[e.node])
             action == Action(e.node, count)
             after == [s EXCEPT !.queue = (@ \ {e}) \cup Sent(e, action, count),
                                !.logs[e.node] = Append(@, e.key)]
         IN IF action.kind = "fail" THEN [after EXCEPT !.failed = e.key]
            ELSE Sequential(after)

Expected ==
    Sequential([queue |-> StartEvents, logs |-> [n \in Nodes |-> <<>>],
                seen |-> <<>>, pending |-> control.at < End, failed |-> NoKey])

-----------------------------------------------------------------------------
(* What a part does in a window. A node that fails does no more, the others go on. *)

RECURSIVE RunEvents(_, _, _)
RunEvents(s, t, end) ==
    LET due == {e \in s.events : e.key[1] < end}
    IN IF due = {} THEN s
       ELSE LET e == First(due)
                count == Len(s.logs[e.node])
                action == Action(e.node, count)
                sent == Sent(e, action, count)
                left == s.events \ {e}
            IN IF action.kind = "fail"
               THEN RunEvents([s EXCEPT !.events = {f \in left : f.node # e.node \/ f.key[1] >= end},
                                        !.failed = SmallestKey({@, e.key})], t, end)
               ELSE RunEvents([s EXCEPT
                        !.events = left \cup {m \in sent : owner[m.node] = t},
                        !.out = [p \in Threads |-> @[p] \cup {m \in sent : owner[m.node] = p /\ p # t}],
                        !.logs[e.node] = Append(@, e.key)], t, end)

WindowOf(events) == IF events = {} THEN Never ELSE Min({e.key[1] \div Window : e \in events})
LastWindow == (limit - 1) \div Window

-----------------------------------------------------------------------------
(* The threads *)

Goto(t, label) == pc' = [pc EXCEPT ![t] = label]
UnchangedMain == UNCHANGED <<script, control, phase, limit, pending, owner, seen>>

Count == Cardinality(Threads)
Other(t) == ((t + box[t] - 1) % Count) + 1      \* its own box stays empty
NextBox(t, label) ==
    IF box[t] < Count - 1
    THEN box' = [box EXCEPT ![t] = @ + 1] /\ UNCHANGED pc
    ELSE box' = [box EXCEPT ![t] = 1] /\ Goto(t, label)

(* Empties one box of the other side at a time, after the last window too. *)
Receive(t) ==
    /\ pc[t] \in {"receive", "drain"}
    /\ LET from == <<1 - side[t], t, Other(t)>>
       IN /\ calendar' = [calendar EXCEPT ![t] = @ \cup mail[from]]
          /\ mail' = [mail EXCEPT ![from] = {}]
    /\ NextBox(t, IF pc[t] = "drain" THEN "done" ELSE "run")
    /\ UnchangedMain
    /\ UNCHANGED <<logs, failure, side, now, round, out, team, ranTo>>

Run(t) ==
    /\ pc[t] = "run"
    /\ LET end == Min({(now[t] + 1) * Window, limit})
           s == RunEvents([events |-> calendar[t], logs |-> logs, out |-> out[t],
                           failed |-> failure[t]], t, end)
       IN /\ calendar' = [calendar EXCEPT ![t] = s.events]
          /\ logs' = s.logs
          /\ out' = [out EXCEPT ![t] = s.out]
          /\ failure' = [failure EXCEPT ![t] = s.failed]
          /\ ranTo' = [ranTo EXCEPT ![t] = end]
    /\ Goto(t, "post")
    /\ UnchangedMain
    /\ UNCHANGED <<side, now, box, round, mail, team>>

(* Fills one box at a time. The thread remembers the first window it sent to. *)
Post(t) ==
    /\ pc[t] = "post"
    /\ mail' = [mail EXCEPT ![<<side[t], Other(t), t>>] = @ \cup out[t][Other(t)]]
    /\ NextBox(t, "look")
    /\ UnchangedMain
    /\ UNCHANGED <<calendar, logs, failure, side, now, round, out, team, ranTo>>

(* Reads the round without the mutex. *)
Look(t) ==
    /\ pc[t] = "look"
    /\ round' = [round EXCEPT ![t] = team.round]
    /\ Goto(t, "arrive")
    /\ UnchangedMain
    /\ UNCHANGED <<calendar, logs, failure, side, now, box, out, mail, team, ranTo>>

Arrive(t) ==
    /\ pc[t] = "arrive"
    /\ LET first == WindowOf(calendar[t] \cup UNION {out[t][p] : p \in Threads})
           next == Min({team.next, first})
           failed == team.failed \/ failure[t] # NoKey
           ends == now[t] = LastWindow \/ next > LastWindow
       IN IF team.abandoned THEN Goto(t, "done") /\ UNCHANGED team
          ELSE IF team.arrived + 1 < Count
          THEN /\ team' = [team EXCEPT !.arrived = @ + 1, !.next = next, !.failed = failed]
               /\ Goto(t, "wait")
          ELSE \* the last one may also stop to use other parts or threads
               \E stop \in BOOLEAN :
                 /\ team' = [team EXCEPT !.round = @ + 1, !.arrived = 0, !.next = Never,
                                         !.failed = FALSE, !.ended = ends,
                                         !.window = IF failed \/ ends \/ stop THEN Never ELSE next]
                 /\ pc' = [u \in Threads |-> IF pc[u] = "asleep" \/ u = t THEN "wait" ELSE pc[u]]
    /\ out' = [out EXCEPT ![t] = [p \in Threads |-> {}]]
    /\ UnchangedMain
    /\ UNCHANGED <<calendar, logs, failure, side, now, box, round, mail, ranTo>>

(* Both the check and going to sleep hold the mutex. *)
Sleep(t) ==
    /\ pc[t] = "wait" /\ team.round = round[t]
    /\ Goto(t, "asleep")
    /\ UnchangedMain
    /\ UNCHANGED <<calendar, logs, failure, side, now, box, round, out, mail, team, ranTo>>

Leave(t) ==
    /\ pc[t] = "wait" /\ team.round # round[t]
    /\ side' = [side EXCEPT ![t] = 1 - @]
    /\ now' = [now EXCEPT ![t] = team.window]
    /\ Goto(t, IF team.window = Never THEN "drain" ELSE "receive")
    /\ UnchangedMain
    /\ UNCHANGED <<calendar, logs, failure, box, round, out, mail, team, ranTo>>

(* A thread dies between two steps of its own, or was never started. *)
Lose(t) ==
    /\ ~team.abandoned
    /\ pc[t] \in {"receive", "run", "post", "look"}
    /\ team' = [team EXCEPT !.abandoned = TRUE, !.round = @ + 1, !.window = Never]
    /\ pc' = [u \in Threads |-> IF u = t THEN "done" ELSE IF pc[u] = "asleep" THEN "wait" ELSE pc[u]]
    /\ UnchangedMain
    /\ UNCHANGED <<calendar, logs, failure, side, now, box, round, out, mail, ranTo>>

-----------------------------------------------------------------------------
(* The main thread, while there are no others *)

AllEvents == UNION {calendar[t] : t \in Threads}

Start ==
    /\ phase = "start"
    /\ IF WindowOf(AllEvents) > LastWindow
       THEN phase' = "control" /\ UNCHANGED <<owner, calendar, threadVars>>
       ELSE \E shift \in {0, 1} :
            LET split == [n \in Nodes |-> ((n + shift) % Count) + 1]
            IN /\ phase' = "windows"
               /\ owner' = split
               /\ calendar' = [t \in Threads |-> {e \in AllEvents : split[e.node] = t}]
               /\ pc' = [t \in Threads |-> "receive"]
               /\ side' = [t \in Threads |-> 0]
               /\ now' = [t \in Threads |-> WindowOf(AllEvents)]
               /\ box' = [t \in Threads |-> 1]
               /\ team' = [arrived |-> 0, next |-> Never, failed |-> FALSE, round |-> 0,
                           window |-> WindowOf(AllEvents), ended |-> FALSE, abandoned |-> FALSE]
               /\ round' = [t \in Threads |-> 0]
               /\ ranTo' = [t \in Threads |-> 0]
               /\ UNCHANGED <<out, mail>>
    /\ UNCHANGED <<script, control, limit, pending, logs, seen, failure>>

Join ==
    /\ phase = "windows"
    /\ \A t \in Threads : pc[t] = "done"
    /\ phase' = IF team.abandoned \/ \E t \in Threads : failure[t] # NoKey THEN "end"
                ELSE IF team.ended THEN "control" ELSE "start"
    /\ UNCHANGED <<script, control, limit, pending, owner, calendar, logs, seen, failure, threadVars>>

Control ==
    /\ phase = "control"
    /\ IF pending
       THEN /\ seen' = logs
            /\ pending' = FALSE
            /\ limit' = End
            /\ phase' = IF control.stops THEN "end" ELSE "start"
            /\ calendar' = IF control.stops THEN calendar
                           ELSE [calendar EXCEPT ![owner[1]] = @ \cup {ControlEvent}]
       ELSE phase' = "end" /\ UNCHANGED <<seen, pending, limit, calendar>>
    /\ UNCHANGED <<script, control, owner, logs, failure, threadVars>>

-----------------------------------------------------------------------------

Init ==
    /\ script \in {s \in [Nodes -> [1..Acts -> UNION {Actions(n) : n \in Nodes}]] :
                      \A n \in Nodes, i \in 1..Acts : s[n][i] \in Actions(n)}
    \* one at `End` never runs
    /\ control \in {[at |-> at, stops |-> stops] : at \in ControlTimes, stops \in BOOLEAN}
                      \cup {[at |-> End, stops |-> FALSE]}
    /\ phase = "start"
    /\ limit = control.at
    /\ pending = (control.at < End)
    /\ owner = [n \in Nodes |-> 1]
    /\ calendar = [t \in Threads |-> IF t = 1 THEN StartEvents ELSE {}]
    /\ logs = [n \in Nodes |-> <<>>]
    /\ seen = <<>>
    /\ failure = [t \in Threads |-> NoKey]
    /\ pc = [t \in Threads |-> "done"]
    /\ side = [t \in Threads |-> 0]
    /\ now = [t \in Threads |-> 0]
    /\ box = [t \in Threads |-> 1]
    /\ round = [t \in Threads |-> 0]
    /\ out = [t \in Threads |-> [p \in Threads |-> {}]]
    /\ mail = [b \in {0, 1} \X Threads \X Threads |-> {}]
    /\ team = [arrived |-> 0, next |-> Never, failed |-> FALSE, round |-> 0,
               window |-> 0, ended |-> FALSE, abandoned |-> FALSE]
    /\ ranTo = [t \in Threads |-> 0]

Step(t) == Receive(t) \/ Run(t) \/ Post(t) \/ Look(t) \/ Arrive(t) \/ Sleep(t) \/ Leave(t)
Finished == phase = "end" /\ UNCHANGED vars
Next == Start \/ Join \/ Control \/ Finished \/ \E t \in Threads : Step(t) \/ Lose(t)
Spec == Init /\ [][Next]_vars /\ WF_vars(Next)

-----------------------------------------------------------------------------

(* No message is due in a window that its receiver has already run. *)
NoLateMessage ==
    phase = "windows" =>
        /\ \A b \in DOMAIN mail : \A m \in mail[b] : m.key[1] >= ranTo[b[2]]
        /\ \A t, p \in Threads : \A m \in out[t][p] : m.key[1] >= ranTo[p]

(* A thread fills only empty boxes. *)
NoMailLeftBehind ==
    /\ \A t \in Threads : pc[t] = "post" => mail[<<side[t], Other(t), t>>] = {}
    /\ phase \in {"start", "control"} => \A b \in DOMAIN mail : mail[b] = {}

(* The same events in the same order, the same view for the control and the same error. *)
OneResult ==
    (phase = "end" /\ ~team.abandoned) =>
        LET expected == Expected
            failed == SmallestKey({failure[t] : t \in Threads})
        IN /\ failed = expected.failed
           /\ seen = expected.seen
           /\ failed = NoKey => logs = expected.logs

Termination == <>(phase = "end")
=============================================================================
