# Test data of easylabs-legacy-import

Every file here is one of two kinds:

* **Copied.** A file the old program shipped or wrote. The copies are kept unchanged:
  `.gitattributes` keeps their line ends, and the tests check checksums the old files
  state.
* **Made.** A file written for the tests. The four model files hold weights. Their
  numbers come from the formula in `tests/common/synthetic.rs`, not from a training run.
  `tests/weights.rs` (`the_model_samples_are_made_by_their_formula`) checks that each file
  is byte for byte what the formula makes. So the repository holds no learned value of
  any model.

None of the files holds a user path, a user name or a personal name. Several hold
example texts in German, like the old program. Files the tests make while they run
(manifests, receipts, tensor graphs, checkpoints of other versions, safetensors weights)
are built in the test that uses them and are never stored. The test says so wherever no
real file of a format exists.

| File | Kind | What it is, or how it is made |
|---|---|---|
| `architektur/Beispiel_GRU.json` | copied | an example of the architecture lab |
| `architektur/Beispiel_Transformer.json` | copied | an example of the architecture lab |
| `architektur/Lauf_Transformer_A01/architecture.json` | copied | the architecture of a run of the lab |
| `architektur/Lauf_Transformer_A01/report.json` | copied | the report of that run (loss trace of a task the runner made up) |
| `algorithmen/Graph_A.json` | copied | an example of the algorithm workshop |
| `classic/Qwen_Beispielprojekt.json` | copied | the example project of the browser studio |
| `plattform/beispiel_plattform.json` | copied | the example project of the platform |
| `plattform/letzter_plattformlauf.json` | copied | the trace of a platform run |
| `job/job.json` | copied | a fixed text job of a self-test |
| `job/unsupported.json` | copied | the same job with a GPU request, from the same self-test |
| `job/train.txt`, `job/sft.jsonl`, `job/eval.jsonl` | copied | the data of that job (short example texts of the self-test) |
| `worker-output/report.json` | copied | the report of the worker for that job |
| `misc/limits.json` | copied | the hard limits of a capped self-test run |
| `misc/lab-smoke.json` | copied | the self-test report of the lab |
| `settings/Native-Preferences.json` | made | written by hand in the layout of the settings file of the old program: switches and a compute budget |
| `worker-output/pre-checkpoint.json` | made | `synthetic::checkpoint`: a checkpoint of the byte model (width 12, window 4) in the layout the old worker wrote. It names the three files of `job/` by checksum, and its counters and learning rates are those of the fixed job. The weights come from the formula |
| `adapt/adapter.json` | made | `synthetic::adapter` with rank 4: a LoRA adapter in the layout of the old program. The checksums of base and data are those of a self-test, the factors come from the formula |
| `adapt/output-bias.json` | made | `synthetic::adapter` with rank 0: an output bias in the layout of the old program. The checksums are those of a self-test, the bias comes from the formula |
| `misc/smollm2-adapter.json` | made | `synthetic::calibration`: a calibration of SmolLM2 in the layout of the old program. The token ids of " Yes" and " No" are those of the public SmolLM2 tokenizer, the checksums are those of a self-test, and the two bias values (0.75, -0.5) are made up |
| `.gitattributes` | made | keeps every file byte for byte (`-text`) |

The weights of the architecture lab (`model.safetensors` beside the run) are not stored:
the repository ignores `*.safetensors`. `tests/common/mod.rs` (`transformer_weights`)
makes a small file with the names and shapes the lab wrote, filled with a fixed formula.
