----------------------------- MODULE ComposerContextBroken -----------------------------
EXTENDS ComposerContext

BrokenNext == Actions(FALSE)
BrokenSpec == Init /\ [][BrokenNext]_vars
=============================================================================
