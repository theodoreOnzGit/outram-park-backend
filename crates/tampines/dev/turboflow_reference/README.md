# TurboFlow reference harness (gh:#2044)

`generate.py` runs TurboFlow (`turbo-sim/TurboFlow` at `cd4b28b`, MIT)
unmodified and writes the JSON references that the mean-line turbine port's
tests read (`../../verification_and_validation/turboflow_meanline/reference/`).
Plan and gates: `../../verification_and_validation/turboflow_meanline/PLAN.md`.

```bash
git clone https://github.com/turbo-sim/TurboFlow /path/outside/repo/TurboFlow
git -C /path/outside/repo/TurboFlow checkout cd4b28b
python3 -m venv /path/venv
/path/venv/bin/pip install "numpy>=1.26.4,<2" "scipy>=1.13.1,<2" "matplotlib>=3.9,<4" \
  "pandas>=2.2.2,<3" "openpyxl>=3.1.2,<4" "CoolProp>=6.6.0,<7" "PyYAML>=6.0.1,<7" \
  "toml>=0.10.2" "pydantic>=2.7.2,<3" "cycler>=0.12.1" "jinja2>=3.1.6"
cd /some/other/dir
/path/venv/bin/python -I <repo>/crates/tampines/dev/turboflow_reference/generate.py \
  /path/outside/repo/TurboFlow <repo>/crates/tampines/verification_and_validation/turboflow_meanline/reference
```

The script refuses a clone that is not at `cd4b28b`. The versions used for
the committed references (Python 3.11.18, numpy 1.26.4, scipy 1.17.1,
CoolProp 6.8.0) are recorded in every file. Run from outside the clone;
TurboFlow's code is never copied into this repository, only the numbers it
computes. The harness is not part of the crate's build or test.
