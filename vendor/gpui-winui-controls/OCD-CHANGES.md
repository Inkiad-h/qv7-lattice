A copy of gpui-winui-controls 0.1.0 (Apache-2.0), with five changes. All are marked with `OCD:` in the source.

1. Positions in lists are counted from zero, as GPUI expects. Screen readers said one too many.
2. `list_view_item.rs`: the height of a row is only noted when the selection mark needs it.
3. `auto_suggest_box.rs`: `focus_request`, so that typing anywhere can go on in the search.
4. `field.rs`, `text_block.rs`: a font family of its own does not let the text grow twice.
5. `info_badge.rs`: a badge with a number grows with the text size of Windows.
