# Two-guitar import fixture

The Too Loud contributors created [duo.gp](duo.gp) from the repository's original
[open E exercise](../s1-guitar-synthetic.gp). It is covered by the [repository
license](../../../../LICENSE).

The container declares GP8.1.4 and orders tracks 9 and 3. Their XML declarations
appear in the opposite order. In the shared 4/4 bar, guitar 1 plays an open E4
quarter on beat 1 followed by three quarter rests. Guitar 2 plays E4 on beats 1
and 2 and rests on beats 3 and 4. The sounded beats reuse one source beat and note
definition. Every occurrence must acquire its own event and note identities.

Regenerate the stored ZIP with fixed timestamps using Python's standard library.

```sh
python3 tests/fixtures/import/tracks/generate_duo.py
```
