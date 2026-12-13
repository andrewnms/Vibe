//! Every keyboard action gx defines. Keymaps bind keys to these.

use gpui::actions;

actions!(
    gx,
    [
        Submit, Newline, Escape, NewConversation, OpenFolder, NewBlankWorkspace,
        Backspace, BackspaceWord, BackspaceLine, Delete, DeleteWord, DeleteLine,
        Left, Right, SelectLeft, SelectRight, WordLeft, WordRight, SelectWordLeft, SelectWordRight,
        LineStart, LineEnd, SelectLineStart, SelectLineEnd, DocStart, DocEnd, SelectDocStart, SelectDocEnd,
        Up, Down, SelectUp, SelectDown, SelectAll, Copy, Cut, Paste, Undo, Redo, CharacterPalette,
        Complete, CycleMode,
        Quit, CloseWindow, ZoomIn, ZoomOut, ZoomReset, TogglePalette, OpenSettings, OpenExtensions, ExportConversation, CheckForUpdates,
        CycleAppearance, ToggleHistory, ToggleTopbarIcons, Minimize, ToggleBrowser, ToggleChanges, ToggleFiles, ToggleTerminal, SaveFile, Find, FindReplace, SearchWorkspace, Space,
        ToggleComment, ToggleBlockComment, IndentLines, OutdentLines, MoveLineUp, MoveLineDown, CopyLineUp, CopyLineDown,
        DeleteLines, InsertLineBelow, InsertLineAbove, SelectLine, SelectNextOccurrence, FindNext, FindPrevious,
        NewWindow, OpenShortcuts, ToggleSwitcher, SplitRight, SplitDown, TogglePaneZoom, ClosePane,
        NextWorkspace, PreviousWorkspace, NavigateBack, NavigateForward, ToggleInbox,
        ToggleWorkspaceGrid, NewWorkspace, CloseWorkspace,
        Workspace1, Workspace2, Workspace3, Workspace4, Workspace5, Workspace6, Workspace7, Workspace8, Workspace9,
    ]
);
