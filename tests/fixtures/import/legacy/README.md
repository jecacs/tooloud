# Original legacy guitar controls

[open-e.gpif](open-e.gpif) was written for Too Loud. It contains two open E
strings in one quarter-note chord, a dotted half rest, two forte marks and an
opening quarter tempo of 90. The integration tests make BCFS and BCFZ
containers around the same XML in memory.

The GP5 controls are original byte fixtures generated in
[import_legacy.rs](../../../../apps/desktop/session/tests/import_legacy.rs).
They use isolated open guitar notes, rests and variants of the same fields.
