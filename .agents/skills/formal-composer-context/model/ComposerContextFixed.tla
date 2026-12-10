----------------------------- MODULE ComposerContextFixed -----------------------------
EXTENDS Naturals

Chats == {"A", "B"}
None == "None"
MaxVer == 2

VARIABLES selected, draftOrigin, draftVer, editingChat, replyChat,
          inflight, inflightOrigin, inflightVer, inflightKind,
          badSend, badSilentEdit, badClear, badSingle

vars == <<selected, draftOrigin, draftVer, editingChat, replyChat,
          inflight, inflightOrigin, inflightVer, inflightKind,
          badSend, badSilentEdit, badClear, badSingle>>

Bump(v) == IF v < MaxVer THEN v + 1 ELSE v

Init ==
    /\ selected = "A"
    /\ draftOrigin = None
    /\ draftVer = 0
    /\ editingChat = None
    /\ replyChat = None
    /\ inflight = FALSE
    /\ inflightOrigin = None
    /\ inflightVer = 0
    /\ inflightKind = None
    /\ badSend = FALSE
    /\ badSilentEdit = FALSE
    /\ badClear = FALSE
    /\ badSingle = FALSE

Select(c) ==
    /\ c \in Chats
    /\ selected' = c
    /\ draftOrigin' = None
    /\ draftVer' = 0
    /\ editingChat' = None
    /\ replyChat' = None
    /\ UNCHANGED <<inflight, inflightOrigin, inflightVer, inflightKind,
                   badSend, badSilentEdit, badClear, badSingle>>

Type ==
    /\ draftOrigin' = selected
    /\ draftVer' = Bump(draftVer)
    /\ UNCHANGED <<selected, editingChat, replyChat,
                   inflight, inflightOrigin, inflightVer, inflightKind,
                   badSend, badSilentEdit, badClear, badSingle>>

StartEdit ==
    /\ editingChat' = selected
    /\ draftOrigin' = selected
    /\ draftVer' = Bump(draftVer)
    /\ replyChat' = None
    /\ UNCHANGED <<selected, inflight, inflightOrigin, inflightVer, inflightKind,
                   badSend, badSilentEdit, badClear, badSingle>>

StartReply ==
    /\ replyChat' = selected
    /\ editingChat' = None
    /\ UNCHANGED <<selected, draftOrigin, draftVer,
                   inflight, inflightOrigin, inflightVer, inflightKind,
                   badSend, badSilentEdit, badClear, badSingle>>

Submit ==
    LET replyBad == replyChat /= None /\ replyChat /= selected
    IN IF inflight
       THEN UNCHANGED vars
       ELSE IF editingChat /= None
            THEN IF editingChat /= selected
                 THEN /\ badSilentEdit' = TRUE
                      /\ UNCHANGED <<selected, draftOrigin, draftVer, editingChat, replyChat,
                                     inflight, inflightOrigin, inflightVer, inflightKind,
                                     badSend, badClear, badSingle>>
                 ELSE /\ inflight' = TRUE
                      /\ inflightOrigin' = draftOrigin
                      /\ inflightVer' = draftVer
                      /\ inflightKind' = "Edit"
                      /\ badSend' = (badSend \/ (draftOrigin /= selected) \/ replyBad)
                      /\ UNCHANGED <<selected, draftOrigin, draftVer, editingChat, replyChat,
                                     badSilentEdit, badClear, badSingle>>
            ELSE IF draftOrigin = None \/ draftVer = 0
                 THEN UNCHANGED vars
                 ELSE /\ inflight' = TRUE
                      /\ inflightOrigin' = draftOrigin
                      /\ inflightVer' = draftVer
                      /\ inflightKind' = "Send"
                      /\ badSend' = (badSend \/ (draftOrigin /= selected) \/ replyBad)
                      /\ UNCHANGED <<selected, draftOrigin, draftVer, editingChat, replyChat,
                                     badSilentEdit, badClear, badSingle>>

WriteDone ==
    /\ inflight
    /\ inflight' = FALSE
    /\ inflightKind' = None
    /\ IF inflightKind \in {"Send", "Edit"}
       THEN IF draftOrigin = inflightOrigin /\ draftVer = inflightVer
                 /\ editingChat \in {None, inflightOrigin}
                 /\ replyChat \in {None, inflightOrigin}
            THEN /\ badClear' = badClear
                 /\ draftOrigin' = None
                 /\ draftVer' = 0
                 /\ editingChat' = None
                 /\ replyChat' = None
                 /\ UNCHANGED <<selected, inflightOrigin, inflightVer,
                                badSend, badSilentEdit, badSingle>>
            ELSE /\ badClear' = badClear
                 /\ UNCHANGED <<selected, draftOrigin, draftVer, editingChat, replyChat,
                                inflightOrigin, inflightVer,
                                badSend, badSilentEdit, badSingle>>
       ELSE /\ badClear' = badClear
            /\ UNCHANGED <<selected, draftOrigin, draftVer, editingChat, replyChat,
                           inflightOrigin, inflightVer,
                           badSend, badSilentEdit, badSingle>>

WriteFailed ==
    /\ inflight
    /\ inflight' = FALSE
    /\ inflightKind' = None
    /\ UNCHANGED <<selected, draftOrigin, draftVer, editingChat, replyChat,
                   inflightOrigin, inflightVer,
                   badSend, badSilentEdit, badClear, badSingle>>

Next ==
    \/ \E c \in Chats : Select(c)
    \/ Type
    \/ StartEdit
    \/ StartReply
    \/ Submit
    \/ WriteDone
    \/ WriteFailed

Spec == Init /\ [][Next]_vars

NoBadSend == ~badSend
NoSilentEdit == ~badSilentEdit
NoBadClear == ~badClear
SingleFlight == ~badSingle
=============================================================================
