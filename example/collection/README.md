# dejavu-team

An example collection: it gives a team an account on every host. The
[example](../) uses it; copy this folder to start your own collection.

| What | Kind | What it does |
| --- | --- | --- |
| `jobs::setup_team` | Job | Creates the team's group and an account for each member, and greets members when they log in |
| `TeamConfig` | Config | `team`, `members` and `shell`, read by `setup_team` |
| `steps::user(ctx, name, opts)` | Step | Makes sure a user exists, with a shell and groups |
| `steps::group(ctx, name)` | Step | Makes sure a group exists |

The greeting comes from [templates/team.sh](templates/team.sh), which is built
into the program. Members who leave `members` keep their account.
