# Two-voice GP8 exercises

`two-voices.gp` is an original generated two-bar notation fixture. It contains a stored `VERSION` marker and a stored `Content/score.gpif` member. The member declares GP8, one standard-tuned acoustic guitar and an opening quarter-note rate of 120. It uses no source recordings or published musical material.

Each bar has eight eighth-note attacks in voice 1. Voice 2 has a dotted eighth, a sixteenth, and three quarter-note attacks. The second voice has an independent attack at quarter offset 3/4. Both voices use explicit mezzo-forte throughout. The original short beaming prefix is followed by two literal zero entries. Definition reuse and a matching duration across both voices are deliberate.

`with-rest.gp` is derived from that original exercise and has no other source. A single replacement in `Content/score.gpif` turns the first `<Notes>2</Notes><Dynamic>MF</Dynamic>` into `<Dynamic>MF</Dynamic>`. This removes the note list of beat 2 and keeps its rhythm and dynamic. Both bars use beat 2, so voice 2 opens each of them with a mezzo-forte dotted eighth rest. Its sixteenth and quarter notes and all of voice 1 are unchanged.

The archive holds `VERSION` and `Content/score.gpif` as stored entries with the fixed timestamp 1 January 1980, 00:00. Its SHA-256 is `78b2cc629f16c550f55b5dda6e1c8bf6ee9bbb12a77e449b668db53c4e0a0f8e`. The [import tests](../../../../apps/desktop/session/tests/import_paired.rs) check the digest and compare the score with the same replacement in `two-voices.gp`. They generate their other variants in memory.
