# TODO: implement merge/rebase indicator

function __moonstep_vcs

    # Colocated repos have both .jj/ and .git/; jj is the source of
    # truth there, so probe jj first.
    if command jj root --ignore-working-copy 2>/dev/null >/dev/null
        __moonstep_jujutsu
    else if command git rev-parse --absolute-git-dir 2>/dev/null >/dev/null
        __moonstep_git
    end

end

#
# Git implementation
#

function __moonstep_git

    __moonstep_git_branch

    # `read -l`, never `-lz`: NUL-delimited reads of a function pipe
    # gain a spurious trailing newline, pushing the status to a new line.
    __moonstep_git_status | read -l status_output
    test -n "$status_output"
    and printf ' %s' $status_output

end

function __moonstep_git_branch
    # -f strips git's trailing newline; -fz would add one back.
    command git branch --show-current 2>/dev/null \
        | read -f branch
    printf '%s' (set_color bryellow)"$branch"
end

# Renders the git status indicators (stash/conflict/staged/dirty/
# untracked/behind/ahead) joined by spaces.
# Adapted from tide.fish's _tide_item_git.fish.
#
# Porcelain v1: column 1 is the index, column 2 the working tree.
function __moonstep_git_status
    set -f reset (set_color reset)
    set -f git_cmd git --no-optional-locks

    set -f git_status (
        command $git_cmd status --porcelain=v1 2>/dev/null
    )

    # `--left-right` emits "<behind>\t<ahead>"
    set -f behind_ahead (
        git rev-list --count \
            --left-right "@{upstream}...HEAD" \
            2>/dev/null \
            | string split --no-empty \t)

    set -f rendered

    # stash
    set -l n (command $git_cmd stash list 2>/dev/null | count)
    test "$n" -gt 0
    and set --append rendered (set_color brmagenta)"Stash $n$reset"

    # conflict
    set -l conflict_pattern '^(?:DD|AU|UD|UA|DU|AA|UU)'
    set -l n (string match -r $conflict_pattern $git_status | count)
    test "$n" -gt 0
    and set --append rendered (set_color brred)"!!$n$reset"

    # Unmerged entries can also match the staged/dirty columns.
    set -f non_conflict_status (string match -rv $conflict_pattern $git_status)

    # staged
    set -l n (string match -r '^[ACDMRT]' $non_conflict_status | count)
    test "$n" -gt 0
    and set --append rendered (set_color brgreen)"+$n$reset"

    # dirty
    set -l n (string match -r '^.[ACDMRT]' $non_conflict_status | count)
    test "$n" -gt 0
    and set --append rendered (set_color bryellow)"~$n$reset"

    # untracked
    set -l n (string match -r '^\?\?' $non_conflict_status | count)
    test "$n" -gt 0
    and set --append rendered (set_color brblue)"?$n$reset"

    # behind / ahead
    if test (count $behind_ahead) -ge 1
        set -l n $behind_ahead[1]
        test "$n" -gt 0
        and set --append rendered (set_color cyan)"Behind $n$reset"
    end
    if test (count $behind_ahead) -ge 2
        set -l n $behind_ahead[2]
        test "$n" -gt 0
        and set --append rendered (set_color cyan)"Ahead $n$reset"
    end

    printf '%s' (string join ' ' $rendered)

end

#
# Jujutsu implementation
#

function __moonstep_jujutsu
    __moonstep_jj_query | read -l line
    set -f fields (string split \t -- "$line")

    set -f change_id $fields[1]
    set -f bookmarks $fields[2]
    set -f conflict $fields[3]
    set -f divergent $fields[4]
    set -f empty $fields[5]
    set -f immutable $fields[6]
    set -f diff_statuses $fields[7]
    set -f conflicted_files $fields[8]
    set -f ahead $fields[9]
    set -f behind $fields[10]
    set -f has_trunk $fields[11]

    set -f reset (set_color reset)
    set -f rendered

    if test -n "$bookmarks"
        set --append rendered (set_color bryellow)"$bookmarks"
    else
        set --append rendered (set_color bryellow)"$change_id"
    end

    # Without a real trunk, the ahead count spans all of history.
    if test "$has_trunk" = 1
        test "$ahead" -gt 0
        and set --append rendered (set_color cyan)"Ahead $ahead$reset"
        test "$behind" -gt 0
        and set --append rendered (set_color cyan)"Behind $behind$reset"
    end

    test "$conflict" = 1
    and set --append rendered (set_color brred)"!!$reset"
    test "$conflict" = 1; and test "$conflicted_files" -gt 0
    and set --append rendered (set_color brred)"C$conflicted_files$reset"

    test "$divergent" = 1
    and set --append rendered (set_color brred)"?$reset"

    test "$empty" = 1
    and set --append rendered (set_color brblack)"(empty)$reset"

    test "$immutable" = 1
    and set --append rendered (set_color brblue)"◆$reset"

    set -f modified_count (string match -ar M -- "$diff_statuses" | count)
    test "$modified_count" -gt 0
    and set --append rendered (set_color bryellow)"~$modified_count$reset"

    set -f added_count (string match -ar A -- "$diff_statuses" | count)
    test "$added_count" -gt 0
    and set --append rendered (set_color brgreen)"+$added_count$reset"

    set -f deleted_count (string match -ar D -- "$diff_statuses" | count)
    test "$deleted_count" -gt 0
    and set --append rendered (set_color brred)"-$deleted_count$reset"

    # R and C are jj's renamed and copied statuses.
    set -f moved_count (string match -ar '[RC]' -- "$diff_statuses" | count)
    test "$moved_count" -gt 0
    and set --append rendered (set_color brmagenta)"»$moved_count$reset"

    printf '%s' (string join ' ' $rendered)
end

function __moonstep_jj_query
    # Snapshotting @ is required; --ignore-working-copy would leave the
    # file stats stale.
    #
    # `separate` would drop the empty fields and shift the later
    # indices; `concat` keeps them.
    command jj log --no-graph --no-pager \
        --color=never \
        -r '@' \
        -T '
            concat(
                change_id.shortest(),
                "\t", local_bookmarks.join(","),
                "\t", if(conflict, "1", "0"),
                "\t", if(divergent, "1", "0"),
                "\t", if(empty, "1", "0"),
                "\t", if(immutable, "1", "0"),
                "\t", self.diff().files().map(|f| f.status_char()).join(""),
                "\t", self.conflicted_files().len(),
                "\t", revset("(trunk()..@) ~ @").len(),
                "\t", revset("::trunk() & ~::@").len(),
                "\t", if(revset("trunk() ~ root()").len() == 1, "1", "0")
            )
        ' 2>/dev/null
end
