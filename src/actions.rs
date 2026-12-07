//! Every user-visible command. Key bindings live in `keymap.rs`.

use gpui::actions;

actions!(
    explorer,
    [
        // selection / focus
        SelectNext,
        SelectPrev,
        SelectFirst,
        SelectLast,
        PageDown,
        PageUp,
        ExtendNext,
        ExtendPrev,
        ExtendFirst,
        ExtendLast,
        ExtendPageDown,
        ExtendPageUp,
        FocusNext,
        FocusPrev,
        SelectFocused,
        ToggleFocused,
        ToggleMark,
        SelectAll,
        ClearSelection,
        // navigation
        OpenSelected,
        GoParent,
        GoBack,
        GoForward,
        Refresh,
        EditPath,
        ShowBookmarks,
        ShowDrives,
        ToggleBookmark,
        SwitchPane,
        // view
        ToggleHidden,
        ToggleTree,
        ToggleView,
        CycleSort,
        ReverseSort,
        StartFilter,
        // file operations
        StartRename,
        StartBulkRename,
        StartNewFolder,
        DeleteToTrash,
        StartDelete,
        StartPermanentDelete,
        CopyEntry,
        CutEntry,
        PasteEntry,
        Undo,
        CopyToOther,
        MoveToOther,
        // one-line prompt
        PromptConfirm,
        PromptCancel,
        PromptBackspace,
        PromptDelete,
        PromptLeft,
        PromptRight,
        PromptHome,
        PromptEnd,
        PromptPaste,
        // list picker (bookmarks, drives)
        PickNext,
        PickPrev,
        PickConfirm,
        PickRemove,
        PickMoveUp,
        PickMoveDown
    ]
);
