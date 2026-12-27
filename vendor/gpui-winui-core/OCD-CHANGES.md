A copy of gpui-winui-core 0.1.0 (Apache-2.0), with two changes, marked with `OCD:` in the source.

1. `text.rs`: Windows 10 has no "Segoe Fluent Icons". There, "Segoe MDL2 Assets" comes first. `has_fluent_icons`
   tells which one it is.
2. `text.rs`, `system.rs`: text follows "Text size" in Windows' settings, up to 225%, also while the window is open.
   The formula is the one of XAML. Icons keep their size.
