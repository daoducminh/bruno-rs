# Third-party material

bruno-rs is an unofficial port of [Bruno](https://github.com/usebruno/bruno). It is not made or
endorsed by the Bruno project, and "Bruno" is that project's name.

## Copied into this repository

| What | Where | Licence |
| --- | --- | --- |
| The six grammars of the `.bru` language, from Bruno | `crates/bruno-lang/src/grammars.rs` | MIT, in [LICENSE](LICENSE) |
| Bruno's own test files, as inputs of the recorded cases | `rust/bruno-lang-port/cases.jsonl` | MIT, in [LICENSE](LICENSE) |
| JavaScript libraries that scripts can `require`: ajv, ajv-formats, atob, btoa, buffer, chai, chai-string, crypto-js, moment, tv4 and what they depend on | `crates/bruno-engine/js/libs/` | [libs.licenses.txt](crates/bruno-engine/js/libs.licenses.txt) |
| File extensions and their content types, from mime-db and mime-types | `crates/bruno-engine/js/mime.types` | [libs.licenses.txt](crates/bruno-engine/js/libs.licenses.txt) |

`tools/bundle-libs.mjs` makes the last two and their licence file.

The program itself also contains the Rust crates in `Cargo.lock`, each under its own licence. One of
them is data: the certificates of Mozilla's trusted authorities, from
[webpki-root-certs](https://github.com/rustls/webpki-roots), under the
[Community Data License Agreement – Permissive – Version 2.0](https://cdla.dev/permissive-2-0/).

## Followed in the Rust code

Bruno's behaviour is partly that of the packages it uses. Parts of the Rust code follow their
source closely.

| Package | Followed in | Licence and notice |
| --- | --- | --- |
| Node.js 22 (`util.inspect`, `url`, error texts) | `inspect.rs`, `address.rs`, `files.rs`, `http.rs`, `unpack.rs` | MIT, Copyright Node.js contributors |
| llhttp 9 (which replies are valid, error texts) | `reply.rs` | MIT, Copyright © 2018 Fedor Indutny |
| V8 12.4 (reading of dates) | `date.rs` | BSD-3-Clause, Copyright 2011 the V8 project authors |
| ohm-js 16.6.0 | `ohm.rs` | MIT, Copyright (c) 2014-2022 Alessandro Warth and the Ohm project contributors |
| axios 1.21.0 | `axios.rs`, `send.rs` | MIT, Copyright (c) 2014-present Matt Zabriskie & Collaborators |
| follow-redirects 1.16.1 | `send.rs` | MIT, Copyright 2014-present Olivier Lalonde, James Talmage, Ruben Verborgh |
| form-data 4.0.6 | `send.rs` | MIT, Copyright (c) 2012 Felix Geisendörfer and contributors |
| proxy-from-env 2.1.0 | `http.rs` | MIT, Copyright (C) 2016-2018 Rob Wu |
| axios-ntlm 1.4.3 | `auth.rs` | MIT, Copyright (c) 2021 CatButtes |
| aws4 1.13.2, aws4-axios 3.4.0 | `auth.rs` | MIT, Copyright 2013 Michael Hart; Copyright (c) 2019-2025 James Bourne |
| jsonwebtoken 9.0.3 | `jwt.rs` | MIT, Copyright (c) 2015 Auth0, Inc. |
| quickjs-emscripten 0.32.0 | `script.rs` | MIT, copyright (c) 2019-2024 Jake Teton-Landis |
| lodash 4.18.1 (`get`, `merge`) | `js.rs` | MIT, Copyright OpenJS Foundation and other contributors; based on Underscore.js, copyright Jeremy Ashkenas, DocumentCloud and Investigative Reporters & Editors |
| @faker-js/faker 9.9.0 (names, formats and many of the words of random values) | `mock.rs` | MIT, Faker - Copyright (c) 2022-2025, voluntary contributions made by many individuals; faker.js - Copyright (c) 2011-2020 Marak Squires |
| decomment 0.9.5 | `decomment.rs` | MIT, Copyright (c) Vitaly Tomilov |
| cli-table3 0.6.5 | `report.rs` | MIT, Copyright (c) 2014 James Talmage |
| tough-cookie 6.0.2 | `cookies.rs` | BSD-3-Clause, Copyright (c) 2015, Salesforce.com, Inc. |
| qs 6.16.1 | `address.rs` | BSD-3-Clause, Copyright (c) 2014, Nathan LaFreniere and other contributors |
| dotenv 16.6.1 | `env.rs` | BSD-2-Clause, Copyright (c) 2015, Scott Motte |
| yaml 2.9.1 | `yaml.rs`, `yaml/` | ISC, Copyright Eemeli Aro |

The text of the MIT licence is in [LICENSE](LICENSE). The others follow.

### BSD licences

tough-cookie, qs, V8 and dotenv, whose BSD-2-Clause licence is without the third condition:

```text
Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### ISC licence

yaml:

```text
Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
```
