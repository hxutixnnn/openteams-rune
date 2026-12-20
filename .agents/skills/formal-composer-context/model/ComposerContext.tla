----------------------------- MODULE ComposerContext -----------------------------
EXTENDS Naturals

Chats == {"A", "B"}
None == "None"
MaxVer == 2
Bump(v) == IF v < MaxVer THEN v + 1 ELSE v
Empty == [owner |-> None, version |-> 0]

VARIABLES selected, drafts, current, edit, reply, flight, badSend, silentEdit, badClear, doubled
vars == <<selected, drafts, current, edit, reply, flight, badSend, silentEdit, badClear, doubled>>

Init ==
    /\ selected = "A"
    /\ drafts = [c \in Chats |-> Empty]
    /\ current = Empty
    /\ edit = None
    /\ reply = None
    /\ flight = None
    /\ badSend = FALSE
    /\ silentEdit = FALSE
    /\ badClear = FALSE
    /\ doubled = FALSE

Select(c) ==
    /\ c \in Chats \ {selected}
    /\ selected' = c
    /\ current' = drafts[c]
    /\ edit' = None
    /\ reply' = None
    /\ UNCHANGED <<drafts, flight, badSend, silentEdit, badClear, doubled>>

Change ==
    /\ current' = [owner |-> selected, version |-> Bump(current.version)]
    /\ drafts' = IF edit = None THEN [drafts EXCEPT ![selected] = current'] ELSE drafts
    /\ UNCHANGED <<selected, edit, reply, flight, badSend, silentEdit, badClear, doubled>>

StartEdit ==
    /\ edit' = selected
    /\ current' = [owner |-> selected, version |-> 1]
    /\ reply' = None
    /\ UNCHANGED <<selected, drafts, flight, badSend, silentEdit, badClear, doubled>>

StartReply ==
    /\ reply' = selected
    /\ edit' = None
    /\ current' = drafts[selected]
    /\ UNCHANGED <<selected, drafts, flight, badSend, silentEdit, badClear, doubled>>

Cancel ==
    /\ (edit /= None \/ reply /= None)
    /\ edit' = None
    /\ reply' = None
    /\ current' = drafts[selected]
    /\ UNCHANGED <<selected, drafts, flight, badSend, silentEdit, badClear, doubled>>

Submit(guard) ==
    /\ current.version > 0
    /\ IF (guard /\ flight /= None) \/ (edit /= None /\ edit /= selected)
       THEN UNCHANGED vars
       ELSE /\ flight' = selected
            /\ badSend' = (badSend \/ current.owner /= selected \/ (reply /= None /\ reply /= selected))
            /\ silentEdit' = (silentEdit \/ (edit /= None /\ edit /= flight'))
            /\ doubled' = (doubled \/ flight /= None)
            /\ drafts' = IF edit = None THEN [drafts EXCEPT ![selected] = Empty] ELSE drafts
            /\ current' = drafts'[selected]
            /\ edit' = None
            /\ reply' = None
            /\ UNCHANGED <<selected, badClear>>

Complete ==
    /\ flight /= None
    /\ flight' = None
    /\ UNCHANGED <<selected, current, drafts, edit, reply, badSend, silentEdit, doubled>>
    /\ badClear' = (badClear \/ current' /= current \/ drafts' /= drafts)

Actions(guard) ==
    \/ \E c \in Chats : Select(c)
    \/ Change
    \/ StartEdit
    \/ StartReply
    \/ Cancel
    \/ Submit(guard)
    \/ Complete

Next == Actions(TRUE)
Spec == Init /\ [][Next]_vars
NoBadSend == ~badSend
NoSilentEdit == ~silentEdit
NoBadClear == ~badClear
SingleFlight == ~doubled
=============================================================================
