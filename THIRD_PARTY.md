# Third-party material

bruno-rs is an unofficial port of [Bruno](https://github.com/usebruno/bruno). It is not made or
endorsed by the Bruno project, and "Bruno" is that project's name. The desktop app here has its own
mark, colours and words. Nothing of Bruno's pictures, themes or pages is in it.

## Copied into this repository

| What | Where | Licence |
| --- | --- | --- |
| The six grammars of the `.bru` language, from Bruno | `crates/bruno-lang/src/grammars.rs` | MIT, in [LICENSE](LICENSE) |
| Bruno's own test files, as inputs of the recorded cases | `rust/bruno-lang-port/cases.jsonl` | MIT, in [LICENSE](LICENSE) |
| Word lists and patterns of random values, from Faker | `crates/bruno-core/src/words.rs` | MIT, see @faker-js/faker below |
| JavaScript libraries that scripts can `require`: ajv, ajv-formats, atob, btoa, buffer, chai, chai-string, crypto-js, moment, tv4 and what they depend on | `crates/bruno-engine/js/libs/` | [libs.licenses.txt](crates/bruno-engine/js/libs.licenses.txt) |
| File extensions and their content types, from mime-db and mime-types | `crates/bruno-engine/js/mime.types` | [libs.licenses.txt](crates/bruno-engine/js/libs.licenses.txt) |
| The font Inter 4, only some of its characters | `crates/bruno-app/assets/Inter-*.ttf` | SIL Open Font License 1.1, in [Inter.OFL.txt](crates/bruno-app/assets/Inter.OFL.txt) |
| The font Fira Code, only some of its characters | `crates/bruno-app/assets/FiraCode-Regular.ttf` | SIL Open Font License 1.1, in [FiraCode.OFL.txt](crates/bruno-app/assets/FiraCode.OFL.txt) |
| Some of the Tabler Icons, as a font | `crates/bruno-app/assets/tabler-icons.ttf` | MIT, Copyright (c) 2020-2026 Paweł Kuna |

`tools/bundle-words.mjs` makes the word lists, `tools/bundle-libs.mjs` the libraries, the content types
and their licence file, and `tools/app-assets.py` the fonts.

The programs also contain the Rust crates in `Cargo.lock`, each under its own licence. Two of them are
data. The certificates of Mozilla's trusted authorities come from
[webpki-root-certs](https://github.com/rustls/webpki-roots), under the
[Community Data License Agreement – Permissive – Version 2.0](https://cdla.dev/permissive-2-0/). The
app also has the fonts of [epaint_default_fonts](https://crates.io/crates/epaint_default_fonts) for
characters that its own fonts lack: Ubuntu Light (Ubuntu Font Licence 1.0), Noto Emoji (SIL Open Font
License 1.1), Hack (MIT and Bitstream Vera License) and emoji-icon-font (MIT).

## Followed in the Rust code

Bruno's behaviour is partly that of the packages it uses. Parts of the Rust code follow their
source closely.

| Package | Followed in | Licence and notice |
| --- | --- | --- |
| Node.js 22 (`util.inspect`, `url`, colours, error texts) | `inspect.rs`, `address.rs`, `files.rs`, `http.rs`, `style.rs`, `unpack.rs` | MIT, Copyright Node.js contributors |
| llhttp 9 (which replies are valid, error texts) | `reply.rs` | MIT, Copyright © 2018 Fedor Indutny |
| V8 12.4 (reading of dates, sorting) | `date.rs`, `sort.rs` | BSD-3-Clause, Copyright 2011 and 2018 the V8 project authors. Its way of sorting is that of Python: PSF licence, Copyright (c) 2001 Python Software Foundation; All Rights Reserved |
| OpenSSL 3 (which keys and certificates can be read, error texts) | `pem.rs`, `der.rs`, `pfx.rs` | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0), Copyright The OpenSSL Project Authors |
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
| @faker-js/faker 9.9.0 (random values) | `mock.rs`, `words.rs` | MIT, Faker - Copyright (c) 2022-2025, voluntary contributions made by many individuals; faker.js - Copyright (c) 2011-2020 Marak Squires |
| decomment 0.9.5 | `decomment.rs` | MIT, Copyright (c) Vitaly Tomilov |
| esprima 4.0.1 | `tokens.rs` | BSD-2-Clause, Copyright JS Foundation and other contributors, https://js.foundation/ |
| yargs 17.7.2 | `args.rs` | MIT, Copyright 2010 James Halliday; Modified work Copyright 2014 Contributors |
| yargs-parser 21.1.1 | `args.rs` | ISC, Copyright (c) 2016, Contributors |
| chalk 3.0.0, supports-color 7.2.0 | `style.rs` | MIT, Copyright (c) Sindre Sorhus |
| cli-table3 0.6.5 | `report.rs` | MIT, Copyright (c) 2014 James Talmage |
| tough-cookie 6.0.2 | `cookies.rs` | BSD-3-Clause, Copyright (c) 2015, Salesforce.com, Inc. |
| qs 6.16.1 | `address.rs` | BSD-3-Clause, Copyright (c) 2014, Nathan LaFreniere and other contributors |
| dotenv 16.6.1 | `env.rs` | BSD-2-Clause, Copyright (c) 2015, Scott Motte |
| yaml 2.9.1 | `yaml.rs`, `yaml/` | ISC, Copyright Eemeli Aro |

The text of the MIT licence is in [LICENSE](LICENSE). The others follow.

### BSD licences

tough-cookie, qs and V8. Also dotenv and esprima, whose BSD-2-Clause licences are without the third
condition:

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

yaml and yargs-parser:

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

### PSF licence

The sorting of V8, which is based on Python's. `sort.rs` is written anew in Rust, and merges into a new
list instead of in place:

```text
PYTHON SOFTWARE FOUNDATION LICENSE VERSION 2
--------------------------------------------

1. This LICENSE AGREEMENT is between the Python Software Foundation
("PSF"), and the Individual or Organization ("Licensee") accessing and
otherwise using this software ("Python") in source or binary form and
its associated documentation.

2. Subject to the terms and conditions of this License Agreement, PSF hereby
grants Licensee a nonexclusive, royalty-free, world-wide license to reproduce,
analyze, test, perform and/or display publicly, prepare derivative works,
distribute, and otherwise use Python alone or in any derivative version,
provided, however, that PSF's License Agreement and PSF's notice of copyright,
i.e., "Copyright (c) 2001, 2002, 2003, 2004, 2005, 2006, 2007, 2008, 2009, 2010,
2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023 Python Software Foundation;
All Rights Reserved" are retained in Python alone or in any derivative version
prepared by Licensee.

3. In the event Licensee prepares a derivative work that is based on
or incorporates Python or any part thereof, and wants to make
the derivative work available to others as provided herein, then
Licensee hereby agrees to include in any such work a brief summary of
the changes made to Python.

4. PSF is making Python available to Licensee on an "AS IS"
basis.  PSF MAKES NO REPRESENTATIONS OR WARRANTIES, EXPRESS OR
IMPLIED.  BY WAY OF EXAMPLE, BUT NOT LIMITATION, PSF MAKES NO AND
DISCLAIMS ANY REPRESENTATION OR WARRANTY OF MERCHANTABILITY OR FITNESS
FOR ANY PARTICULAR PURPOSE OR THAT THE USE OF PYTHON WILL NOT
INFRINGE ANY THIRD PARTY RIGHTS.

5. PSF SHALL NOT BE LIABLE TO LICENSEE OR ANY OTHER USERS OF PYTHON
FOR ANY INCIDENTAL, SPECIAL, OR CONSEQUENTIAL DAMAGES OR LOSS AS
A RESULT OF MODIFYING, DISTRIBUTING, OR OTHERWISE USING PYTHON,
OR ANY DERIVATIVE THEREOF, EVEN IF ADVISED OF THE POSSIBILITY THEREOF.

6. This License Agreement will automatically terminate upon a material
breach of its terms and conditions.

7. Nothing in this License Agreement shall be deemed to create any
relationship of agency, partnership, or joint venture between PSF and
Licensee.  This License Agreement does not grant permission to use PSF
trademarks or trade name in a trademark sense to endorse or promote
products or services of Licensee, or any third party.

8. By copying, installing or otherwise using Python, Licensee
agrees to be bound by the terms and conditions of this License
Agreement.
```
