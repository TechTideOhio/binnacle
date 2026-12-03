//! Static shell completion scripts for the `binnacle` CLI.
//!
//! The scripts mirror the argument parser in `main.rs`:
//! - `--root` and `--format` are accepted before the subcommand and after `table` or `doctor`.
//! - `--build` is accepted after `doctor` only.
//! - `run` takes `--quiet`/`-q` and `--pointer <ptr>` before the tool name; everything after the
//!   tool name belongs to the engine.
//!
//! Tool names come from [`STEPS`], so the scripts never call `binnacle` at completion time.

use crate::STEPS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    PowerShell,
}

impl Shell {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "bash" => Ok(Self::Bash),
            "zsh" => Ok(Self::Zsh),
            "fish" => Ok(Self::Fish),
            "powershell" => Ok(Self::PowerShell),
            other => Err(format!(
                "unknown shell '{other}' (expected bash, zsh, fish, or powershell)"
            )),
        }
    }
}

/// Marker in each template that is replaced by the space-separated tool names.
const TOOLS_MARKER: &str = "@TOOLS@";

/// Render the completion script for `shell`.
#[must_use]
pub fn script(shell: Shell) -> String {
    let template = match shell {
        Shell::Bash => BASH,
        Shell::Zsh => ZSH,
        Shell::Fish => FISH,
        Shell::PowerShell => POWERSHELL,
    };
    let tools = STEPS.iter().map(|s| s.tool).collect::<Vec<_>>().join(" ");
    template.replace(TOOLS_MARKER, &tools)
}

const BASH: &str = r#"# bash completion for binnacle
_binnacle() {
    local cur prev cmd="" i=1
    cur="${COMP_WORDS[COMP_CWORD]}"
    prev="${COMP_WORDS[COMP_CWORD-1]}"
    COMPREPLY=()

    # Find the subcommand, skipping global flags and their values.
    while (( i < COMP_CWORD )); do
        case "${COMP_WORDS[i]}" in
            --root|--format) (( i += 2 )) ;;
            *) cmd="${COMP_WORDS[i]}"; break ;;
        esac
    done

    if [[ $cmd == run ]]; then
        (( i += 1 ))
        while (( i < COMP_CWORD )); do
            case "${COMP_WORDS[i]}" in
                --quiet|-q) (( i += 1 )) ;;
                --pointer) (( i += 2 )) ;;
                *) return 0 ;; # tool already given: the rest belongs to the engine
            esac
        done
        # i > COMP_CWORD means the cursor is on the value of --pointer.
        (( i > COMP_CWORD )) && return 0
        COMPREPLY=($(compgen -W "--quiet -q --pointer @TOOLS@" -- "$cur"))
        return 0
    fi

    case "$prev" in
        --root)
            compopt -o filenames 2>/dev/null
            COMPREPLY=($(compgen -d -- "$cur"))
            return 0
            ;;
        --format)
            COMPREPLY=($(compgen -W "json table markdown" -- "$cur"))
            return 0
            ;;
    esac

    local words=""
    case "$cmd" in
        "")
            words="table doctor run completions --root --format"
            (( COMP_CWORD == 1 )) && words="$words --version -V"
            ;;
        table) words="--root --format" ;;
        doctor) words="--root --format --build" ;;
        completions) (( COMP_CWORD == i + 1 )) && words="bash zsh fish powershell" ;;
    esac
    COMPREPLY=($(compgen -W "$words" -- "$cur"))
    return 0
}
complete -o default -F _binnacle binnacle
"#;

const ZSH: &str = r#"#compdef binnacle
# zsh completion for binnacle
_binnacle() {
    local -a tools
    tools=(@TOOLS@)
    local cmd="" i=2

    while (( i < CURRENT )); do
        case ${words[i]} in
            --root|--format) (( i += 2 )) ;;
            *) cmd=${words[i]}; break ;;
        esac
    done

    if [[ $cmd == run ]]; then
        (( i += 1 ))
        while (( i < CURRENT )); do
            case ${words[i]} in
                --quiet|-q) (( i += 1 )) ;;
                --pointer) (( i += 2 )) ;;
                *) _files; return ;;
            esac
        done
        (( i > CURRENT )) && return
        compadd -- --quiet -q --pointer $tools
        return
    fi

    case ${words[CURRENT-1]} in
        --root) _files -/; return ;;
        --format) compadd -- json table markdown; return ;;
    esac

    case $cmd in
        "")
            compadd -- table doctor run completions --root --format
            (( CURRENT == 2 )) && compadd -- --version -V
            ;;
        table) compadd -- --root --format ;;
        doctor) compadd -- --root --format --build ;;
        completions) (( CURRENT == i + 1 )) && compadd -- bash zsh fish powershell ;;
    esac
}

if [[ ${funcstack[1]} == _binnacle ]]; then
    _binnacle "$@"
else
    compdef _binnacle binnacle
fi
"#;

const FISH: &str = r"# fish completion for binnacle
function __binnacle_state
    set -l words (commandline -opc)
    set -e words[1]
    set -l state top
    for word in $words
        switch $state
            case top
                switch $word
                    case --root
                        set state top-root
                    case --format
                        set state top-format
                    case table doctor run completions
                        set state $word
                    case '*'
                        set state done
                end
            case top-root top-format
                set state top
            case table doctor
                switch $word
                    case --root
                        set state $state-root
                    case --format
                        set state $state-format
                end
            case table-root table-format
                set state table
            case doctor-root doctor-format
                set state doctor
            case run
                switch $word
                    case --quiet -q
                    case --pointer
                        set state run-pointer
                    case '*'
                        set state engine
                end
            case run-pointer
                set state run
            case completions
                set state done
        end
    end
    echo $state
end

function __binnacle_in
    contains -- (__binnacle_state) $argv
end

complete -c binnacle -e
complete -c binnacle -n 'not __binnacle_in engine' -f
complete -c binnacle -n '__binnacle_in top' -a 'table doctor run completions'
complete -c binnacle -n '__binnacle_in top top-root table table-root doctor doctor-root' -l root -x -a '(__fish_complete_directories)'
complete -c binnacle -n '__binnacle_in top top-format table table-format doctor doctor-format' -l format -x -a 'json table markdown'
complete -c binnacle -n '__binnacle_in doctor' -l build
complete -c binnacle -n 'test (count (commandline -opc)) -eq 1' -l version -s V
complete -c binnacle -n '__binnacle_in run' -l quiet -s q
complete -c binnacle -n '__binnacle_in run run-pointer' -l pointer -x
complete -c binnacle -n '__binnacle_in run' -a '@TOOLS@'
complete -c binnacle -n '__binnacle_in completions' -a 'bash zsh fish powershell'
";

const POWERSHELL: &str = r#"# PowerShell completion for binnacle
Register-ArgumentCompleter -Native -CommandName binnacle -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    $tools = '@TOOLS@' -split ' '
    # Words typed before the one being completed, without the program name.
    $words = @($commandAst.CommandElements | Select-Object -Skip 1 |
        Where-Object { $_.Extent.EndOffset -lt $cursorPosition } |
        ForEach-Object { $_.Extent.Text })

    $state = 'top'
    foreach ($word in $words) {
        switch ($state) {
            'top' {
                if ($word -eq '--root') { $state = 'top-root' }
                elseif ($word -eq '--format') { $state = 'top-format' }
                elseif ($word -in 'table', 'doctor', 'run', 'completions') { $state = $word }
                else { $state = 'done' }
            }
            { $_ -in 'table', 'doctor' } {
                if ($word -eq '--root') { $state = "$state-root" }
                elseif ($word -eq '--format') { $state = "$state-format" }
            }
            { $_ -in 'top-root', 'top-format' } { $state = 'top' }
            { $_ -in 'table-root', 'table-format' } { $state = 'table' }
            { $_ -in 'doctor-root', 'doctor-format' } { $state = 'doctor' }
            'run' {
                if ($word -eq '--pointer') { $state = 'run-pointer' }
                elseif ($word -notin '--quiet', '-q') { $state = 'engine' }
            }
            'run-pointer' { $state = 'run' }
            'completions' { $state = 'done' }
        }
    }

    # For paths, pointers and engine arguments, return nothing so the shell's default applies.
    $candidates = switch ($state) {
        'top' {
            'table', 'doctor', 'run', 'completions', '--root', '--format'
            if ($words.Count -eq 0) { '--version', '-V' }
        }
        'table' { '--root', '--format' }
        'doctor' { '--root', '--format', '--build' }
        'run' { @('--quiet', '-q', '--pointer') + $tools }
        'completions' { 'bash', 'zsh', 'fish', 'powershell' }
        { $_ -in 'top-format', 'table-format', 'doctor-format' } { 'json', 'table', 'markdown' }
    }

    $candidates | Where-Object { $_ -like "$wordToComplete*" } | ForEach-Object {
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
    }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Shell; 4] = [Shell::Bash, Shell::Zsh, Shell::Fish, Shell::PowerShell];

    #[test]
    fn parses_the_four_shells_and_rejects_others() {
        for (raw, shell) in ["bash", "zsh", "fish", "powershell"].iter().zip(ALL) {
            assert_eq!(Shell::parse(raw), Ok(shell));
        }
        let err = Shell::parse("tcsh").expect_err("tcsh is unsupported");
        assert!(err.contains("tcsh") && err.contains("powershell"));
    }

    #[test]
    fn every_script_lists_all_tools_and_leaves_no_marker() {
        for shell in ALL {
            let text = script(shell);
            assert!(!text.contains(TOOLS_MARKER), "{shell:?} kept the marker");
            let words: Vec<&str> = text
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .collect();
            for step in &STEPS {
                assert!(words.contains(&step.tool), "{shell:?} lacks {}", step.tool);
            }
        }
    }
}
