//! The three realistic chat templates S-11.20's tests check (milestone
//! 24.1): written fresh for this repo, not based on any model's template.

/// A running "ledger" of notes: an instrument list written out with
/// `tojson`, notes listed newest first (`[::-1]`) with a tally kept in a
/// `namespace` filled inside the loop, `trim`, `length`, `is string`,
/// `is iterable`, `is defined`, `.startswith`, `.split`, subscripts and
/// attribute chains (`tools[0].function.name`), `loop.first` and
/// `loop.index0`, and a refusal with `raise_exception`. Written fresh for
/// this repo, not based on any model's template.
pub(super) const TOOLS: &str = r#"{{ bos_token }}{% set shown = messages|length %}{% set shown = shown + 1 %}
{%- set tally = namespace(chars=0, flagged=0, latest='none') -%}
{%- if tools is defined and tools is iterable and tools | length > 0 -%}
    {{- 'INSTRUMENTS ' ~ tools | length ~ ' first=' ~ tools[0].function.name ~ '\\n' -}}
    {%- for tool in tools -%}
        {{- loop.index0 ~ ') ' ~ tool.function.name ~ ' ' -}}
        {{- '<spec>' + tool.function | tojson + '</spec>' ~ "\n" -}}
    {%- endfor -%}
{%- endif -%}
{%- for note in messages[::-1] -%}
    {%- if note.content is string -%}
        {%- set body = note.content | trim -%}
    {%- elif note.content is iterable -%}
        {%- set body = note.content | map(attribute='text') | join(' ') | trim -%}
    {%- else -%}
        {{- raise_exception('a note must be text or a list of parts') -}}
    {%- endif -%}
    {%- set tally.chars = tally.chars + body | length -%}
    {%- if body.startswith('!') -%}
        {%- set tally.flagged = tally.flagged + 1 -%}
    {%- endif -%}
    {%- if loop.first -%}
        {%- set tally.latest = note.role -%}
    {%- endif -%}
    {{- '#' ~ loop.index0 ~ ' [' ~ note.role ~ '] ' ~ body.split('\\n')[0] ~ '\\n' -}}
    {%- if note.tool_calls is defined and note.tool_calls -%}
        {{- ' call ' + note.tool_calls[0].function.name + ' ' + note.tool_calls[0].function.arguments | tojson + '\\n' -}}
    {%- endif -%}
{%- endfor -%}
{{- "TALLY chars=" ~ tally.chars ~ ' flagged=' ~ tally.flagged ~ ' latest=' ~ tally.latest ~ ' shown=' ~ shown ~ "\n" -}}
{%- if add_generation_prompt -%}
    {{- 'NEXT NOTE: ' -}}
{%- endif -%}"#;

/// A "report card": two macros with arguments (one called inside a `+`
/// expression), an `if`/`elif` chain of four `elif`s, nested `if`s, the
/// tests `is not defined`, `not x is defined`, `is mapping`, `is false`,
/// `'key' in mapping`, `not(...)` with no space, `and`/`or` chains, the
/// filters `default`, `trim`, `tojson` and `length`, the string methods
/// `.strip()`, `.strip('\n')`, `.rstrip('\n')`, `.endswith` and `.split`,
/// and the slices `[1:]`, `[-1]` and `[0]`. Written fresh for this repo,
/// not based on any model's template.
pub(super) const HEADERS: &str = r"{%- macro banner(label, width) -%}
    {{- '== ' + label | upper + ' ' + '=' * width + '\\n' -}}
{%- endmacro -%}
{%- macro grade(points, outof) -%}
    {%- if outof == 0 -%}n/a
    {%- elif points * 100 >= outof * 90 -%}A
    {%- elif points * 100 >= outof * 80 -%}B
    {%- elif points * 100 >= outof * 70 -%}C
    {%- elif points * 100 >= outof * 60 -%}D
    {%- else -%}F
    {%- endif -%}
{%- endmacro -%}
{%- set card = namespace(total=0, rows=0, cap=40 * 2) -%}
{%- if title is not defined or title is false -%}
    {%- set title = 'Untitled card' -%}
{%- endif -%}
{%- if not heading is defined -%}
    {%- set heading = title -%}
{%- endif -%}
{{- banner(heading | trim, 4) + banner('card of ' + (student | default('an unnamed pupil')), 2) -}}
{%- if meta is defined and meta is mapping -%}
    {%- if 'student' in meta and not(meta.student is false) or 'class' in meta -%}
        {{- 'Meta ' + meta | tojson + '\\n' -}}
    {%- endif -%}
{%- endif -%}
{%- for row in messages -%}
    {%- if loop.index0 == 0 and row.role == 'system' -%}
        {{- 'Preface: ' + row.content.strip() + '\\n' -}}
    {%- else -%}
        {%- set text = row.content.strip('\\n') -%}
        {%- set card.rows = card.rows + 1 -%}
        {%- set card.total = card.total + text|length -%}
        {%- if text.endswith('?') -%}
            {{- '(' ~ loop.index0 ~ ') ' ~ row.role ~ ' asks: ' ~ text.rstrip('\\n') ~ '\\n' -}}
        {%- else -%}
            {{- '(' ~ loop.index0 ~ ') ' ~ row.role ~ ': ' ~ text.rstrip('\\n') ~ '\\n' -}}
        {%- endif -%}
    {%- endif -%}
    {%- if not loop.last -%}{{- ' then ' + messages[loop.index0 + 1].role + '\n' -}}{%- endif -%}
{%- endfor -%}
{{- 'Opening words: ' + messages[0].content.split(' ')[1:] | join(' ') + '\\n' -}}
{{- 'Last speaker: ' + messages[-1].role + '\\n' -}}
{{- 'Grade: ' + grade(card.total, card.rows * 40) -}}";

/// A strict turn-order checker: a `namespace` field says which role must
/// speak next, a wrong one is refused with `raise_exception`, assistant text
/// sits in a `{% generation %}` block, with `trim`, `not(...)`,
/// `loop.first`, `loop.last`, `loop.index0` and `add_generation_prompt`.
/// Written fresh for this repo, not based on any model's template.
pub(super) const GENERATION: &str = r"{%- set seq = namespace(expect='user', turns=0) -%}
{%- for m in messages -%}
    {%- if m.content is not string -%}
        {%- if m.content is mapping or m.content is iterable -%}
            {{- raise_exception('content must be plain text') -}}
        {%- endif -%}
    {%- endif -%}
    {%- if loop.first and m.role == 'system' -%}
        {{- '<<' + m.content | trim + '>>\\n' -}}
    {%- elif m.role == seq.expect and m.role == 'user' -%}
        {{- '[U] ' + m.content + '\\n' -}}
        {%- set seq.expect = 'assistant' -%}
        {%- set seq.turns = seq.turns + 1 -%}
    {%- elif m.role == seq.expect -%}
        {{- '[A] ' -}}{% generation %}{{- m['content'] -}}{% endgeneration %}{{- '\\n' -}}
        {%- set seq.expect = 'user' -%}
    {%- else -%}
        {{- raise_exception('role ' + m['role'] + ' out of order at message ' ~ loop.index0 ~ ', wanted ' + seq.expect) -}}
    {%- endif -%}
    {%- if loop.last and add_generation_prompt and not(seq.expect == 'user') -%}
        {{- '[A] ' -}}
    {%- endif -%}
    {% if loop.last %}{{ eos_token }}{% endif %}
{%- endfor -%}";
