# Lineage: modified from
# https://github.com/acomagu/fish-async-prompt

# Non-interactive shells (including the render child) skip this file.
status is-interactive || exit 0

# Re-sourcing would register every event handler twice; fish dedups
# function bodies, not bindings.
set -q __moonstep_loaded; and exit 0
set -g __moonstep_loaded

# Universal so the child's writes notify the parent via --on-variable.
set -g __moonstep_prompt_var __moonstep_prompt_{$fish_pid}

# Indexes must match the stubs built in __moonstep_setup.
set -g __moonstep_prompt_fns \
    fish_prompt \
    fish_right_prompt

# `kill` is async; the generation lets a superseded render abort its write.
set -g __moonstep_gen_var __moonstep_prompt_gen_{$fish_pid}
set -g __moonstep_gen 0
set -U $__moonstep_gen_var 0

status fish-path | read -g __moonstep_fish_path

for v in (set -Un | string match "__moonstep_prompt_*")
    set -l pid (string match -r '[0-9]+$' $v)
    test -z "$pid"; and continue
    if not kill -0 $pid 2>/dev/null
        set -eU $v
    end
end

function __moonstep_render_into_uvar
    set -l parts
    for fn in $__moonstep_prompt_fns
        # Keep multi-line output as one element; preserve trailing newlines.
        set --append parts ($fn | string collect --no-trim-newlines)
    end
    set -U $__moonstep_prompt_var $parts
end

# `commandline -f repaint` doesn't mutate the watched uvar, so this
# cannot recurse.
function __moonstep_repaint --on-variable $__moonstep_prompt_var
    commandline -f repaint
end

function __moonstep_setup --on-event fish_prompt
    functions --erase __moonstep_setup

    # Seed the first prompt while the async render is in flight.
    __moonstep_render_into_uvar

    # `%s` keeps prompt content from being a format string. Build the
    # `name[index]` reference as a string; `\$$ref` derefs it in the stub.
    # Originals are kept for manual recovery.
    set -l i 0
    for fn in $__moonstep_prompt_fns
        functions -c $fn __moonstep_orig_$fn
        set i (math $i + 1)
        set -l ref $__moonstep_prompt_var"[$i]"
        eval "
            function $fn
                printf '%s' \$$ref
            end
        "
    end
end

function __moonstep_fire --on-event fish_prompt
    # Capture volatile state before any command clobbers it.
    set -l st $status
    set -l ps $pipestatus
    set -l cd $CMD_DURATION

    # Prompt helpers read these.
    set -g __moonstep_saved_status $st
    set -g __moonstep_saved_pipestatus $ps
    set -g __moonstep_saved_cmd_duration $cd

    # Cancel any in-flight render so it cannot overwrite a newer result.
    if set -q __moonstep_last_pid
        command kill $__moonstep_last_pid 2>/dev/null
    end

    # Bump before spawning so a delayed kill still cannot let a stale
    # child write.
    set -g __moonstep_gen (math $__moonstep_gen + 1)
    set -U $__moonstep_gen_var $__moonstep_gen

    # Parent-expanded; no \$ escaping needed.
    $__moonstep_fish_path -c "
        set -g __moonstep_saved_status $st
        set -g __moonstep_saved_pipestatus $ps
        set -g __moonstep_saved_cmd_duration $cd
        __moonstep_render $__moonstep_prompt_var $__moonstep_gen_var $__moonstep_gen $__moonstep_prompt_fns
    " >/dev/null &

    set -g __moonstep_last_pid $last_pid
    disown
end

function __moonstep_clean --on-event fish_exit
    if set -q __moonstep_last_pid
        command kill $__moonstep_last_pid 2>/dev/null
    end
    set -eU $__moonstep_prompt_var
    set -eU $__moonstep_gen_var
end
