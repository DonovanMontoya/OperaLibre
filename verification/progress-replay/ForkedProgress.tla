--------------------------- MODULE ForkedProgress ---------------------------
EXTENDS Naturals

(* Both windows read sequence 1 before either receives a reply. Each makes
   three edits on its own copy, optionally restarting after its first edit.
   Both saw the seed seek locally. Either can lose its server reply.
   Deliver in any order, including skipped edits and lost-reply retries. *)
CONSTANTS Fresh, CheckBranch, BorrowJournal, ForkMergePolicy
Windows == {"A", "B"}
Seed == <<"seed", 1>>
Edits == Windows \X (2..4)

VARIABLES stored, delivered, deliberate, restart, seedReplies, forkBase, protected, expectedDescendant
vars == <<stored, delivered, deliberate, restart, seedReplies, forkBase, protected, expectedDescendant>>

Init == /\ stored = Seed
        /\ delivered = {}
        /\ deliberate \in SUBSET Windows
        /\ restart \in SUBSET Windows
        /\ seedReplies \in SUBSET Windows
        /\ forkBase = Seed
        /\ protected = {}
        /\ expectedDescendant = Seed

Id(e) == IF Fresh THEN e ELSE Seed
Parent(e) == IF e[2] = 2 THEN Seed ELSE Id(<<e[1], e[2]-1>>)
(* A continues the original run, B forks. A cold writer starts a new run
   with a receipt for the observed prefix of its previous run. *)
FirstBranch(w) == IF w = "A" THEN Seed ELSE <<w, 2>>
Branch(e) == IF e = Seed THEN Seed
             ELSE IF e[1] \in restart /\ e[2] >= 3 THEN <<e[1], 3>>
             ELSE FirstBranch(e[1])
PriorThrough(e, branch) ==
    IF e[1] \in restart /\ e[2] >= 3 /\ branch = FirstBranch(e[1]) THEN 2
    ELSE IF branch = Seed THEN 1 ELSE 0
Deliberate(e) == e[2] = 2 /\ e[1] \in deliberate
Position(e) == (IF e[1] = "A" THEN 4 ELSE 6) + e[2]

Deliver(e, parentId) ==
    LET sibling == e[2] = stored[2] /\ Id(e) # Id(stored)
                   /\ parentId = Parent(stored)
        hasRevision == forkBase = Seed /\ e[1] \in seedReplies
        sawSeek == e[2] > forkBase[2] /\ (Branch(e) = Branch(forkBase)
                   \/ parentId = Id(forkBase) \/ PriorThrough(e, Branch(forkBase)) >= forkBase[2])
        competing == ForkMergePolicy # "off" /\ Branch(e) # Branch(stored)
                     /\ (hasRevision \/ (ForkMergePolicy # "revisionOnly" /\ sawSeek))
        forward == (sibling \/ competing) /\ ~Deliberate(e) /\ ~Deliberate(stored)
                   /\ Position(e) > Position(stored)
        lineage == Branch(e) = Branch(stored) \/ parentId = Id(stored)
                   \/ PriorThrough(e, Branch(stored)) >= stored[2]
        accept == stored = Seed \/ forward
                  \/ (e[2] > stored[2] /\ (~CheckBranch \/ lineage))
    IN /\ stored' = IF accept THEN e ELSE stored
       /\ forkBase' = IF accept /\ Deliberate(e) THEN e
                    ELSE IF accept /\ ForkMergePolicy = "forgetSeek" THEN Seed ELSE forkBase
       /\ protected' = IF accept /\ Deliberate(e) THEN {e[1]} ELSE protected
       /\ expectedDescendant' = IF e[1] = stored[1] /\ e[2] > stored[2] THEN e ELSE Seed
       /\ delivered' = delivered \cup {e}
       /\ UNCHANGED <<deliberate, restart, seedReplies>>

(* A still-playing window can see the other window's receipt before its
   next automatic tick. The clock hasn't adopted that position. *)
TickAfterForeignReceipt(w) ==
    /\ Deliberate(stored) /\ w # stored[1]
    /\ LET e == <<w, 3>>
       IN Deliver(e, IF BorrowJournal THEN Id(stored) ELSE Parent(e))

Next == (\E e \in Edits : Deliver(e, Parent(e)))
        \/ (\E w \in Windows : TickAfterForeignReceipt(w))
Spec == Init /\ [][Next]_vars

ForwardForkConverges ==
    (delivered = Windows \X {2} /\ deliberate = {}) => stored = <<"B", 2>>
AutomaticForksConverge ==
    deliberate = {} => \A e \in delivered : Position(e) <= Position(stored)
PreservesDeliberate == protected = {} \/ stored[1] \in protected
(* A higher edit from the selected window can cover lost intermediate replies,
   including a restart; the latest such delivery cannot be silently dropped. *)
KeepsDescendant == expectedDescendant = Seed \/ stored = expectedDescendant
=============================================================================
