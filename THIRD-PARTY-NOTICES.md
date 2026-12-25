# Third-party notices

EasyLabs is released under the MIT License (Copyright (c) 2026 The EasyLabs authors, see `LICENSE`).
This file names the parts that come from other people and the licences they are under: bundled
fonts, data and code taken over from other projects, and the Rust packages the workspace depends on.

How this list was made: the list of Rust packages in section 4 is generated from `Cargo.lock` by
`cargo run --locked --offline -p easylabs-publish-check -- --write-notices`, which reads the
`license` (or `license-file`) field of exactly that version of each package through
`cargo metadata --offline --locked`, for every platform. Its last column says whether the package
is built into the Windows programs (`easylabs.exe`, `easylabs-worker.exe`, `easylabs-gui.exe`):
that is derived from `cargo tree` with the features of their release build, and counts the
packages that only run while building them (build-dependencies, procedural macros) as well. The
same tool checks that the list and the lock file agree and that every licence allows
distribution under MIT. Sections 1 to 3 were written by hand from the files of the fonts and of
the packages.

The licence texts and notices themselves come with the programs in one file,
`THIRD-PARTY-LICENSES.txt`, which `easylabs-publish-check bundle` writes from the same lock file
(see `docs/building.md`). It holds every package marked "yes" below, the fonts of section 1 and
the parts of section 2 that are marked for it when their crate is part of the programs.

## 1. Bundled fonts

Folder: `assets/fonts/`. The files are unmodified copies of the upstream release archives
(see `assets/fonts/README.md`; checksums in `SHA256SUMS`). Each is under the SIL Open Font
License, Version 1.1 (SPDX: OFL-1.1); the licence text that came with the release is next to the font files.

| Typeface | Release | Upstream | Copyright notice (from the licence file) | Licence file in this repository |
|---|---|---|---|---|
| Inter | v4.1 | https://github.com/rsms/inter/releases/tag/v4.1 | Copyright (c) 2016 The Inter Project Authors (https://github.com/rsms/inter) | `assets/fonts/inter/LICENSE.txt` |
| JetBrains Mono | v2.304 | https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304 | Copyright 2020 The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono) | `assets/fonts/jetbrains-mono/OFL.txt` |

Fonts built into the interface library egui (package `epaint_default_fonts` 0.37.0, used through the
`default_fonts` feature in `easylabs-egui-kit`). The package states the licence
`(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` and ships these fonts with their licence texts. Hack, Ubuntu-Light and the five egui icons (a subset of emoji-icon-font, `egui-icons.ttf`) are always built in; Noto Emoji and the full emoji-icon-font are only built in with the feature `monochrome_emoji_fonts`, which the resolved features of the workspace (`cargo metadata`) do not switch on; they are listed for completeness:

| Font | Licence and notice (from the files in the package) |
|---|---|
| Hack-Regular | MIT License, Copyright (c) 2018 Source Foundry Authors. Contains Bitstream Vera Sans Mono, Copyright 2003 Bitstream Inc., under the Bitstream Vera License with Reserved Font Names "Bitstream" and "Vera"; the DejaVu changes are in the public domain (`Hack-Regular.txt` of the package). |
| emoji-icon-font / egui-icons (subset) | MIT License, Copyright (c) 2014 John Slegers (https://github.com/jslegers/emoji-icon-font). |
| Ubuntu-Light | Copyright 2011 Canonical Ltd., licensed under the Ubuntu Font Licence 1.0 (copyright line read from the font file; design by Dalton Maag Ltd.; licence text `UFL.txt` of the package). "Ubuntu" and "Canonical" are registered trademarks of Canonical Ltd. |
| NotoEmoji-Regular | Copyright 2013 Google Inc. All Rights Reserved. SIL Open Font License 1.1 (`OFL.txt` of the package; the font file itself names Noto Emoji and the SIL OFL 1.1). |

## 2. Data and code taken over from other projects

### 2.1 Unicode character tables (Oniguruma, Unicode Character Database)

<!-- licence-bundle: begin easylabs-tokenizer -->
File `crates/easylabs-tokenizer/src/hf/unicode.rs`. Every program built with the package
`easylabs-tokenizer` contains these tables, so both notices of this section have to be passed on
with every binary distribution of such a program (both licences ask for the notice in the
documentation that comes with it; this file is meant to ship next to the program). The ranges
`CR_L`, `CR_M`, `CR_N` and `CR_Space` are copied from
`oniguruma/src/unicode_property_data.c` of the Rust package `onig_sys` 69.9.3 (Oniguruma 6.9.10, Unicode 16.0). Oniguruma is
under the BSD 2-clause licence (the data in turn comes from the Unicode Character Database). Notice, copied
from the file `oniguruma/COPYING` of that package:

~~~text
Oniguruma LICENSE
-----------------

Copyright (c) 2002-2021  K.Kosako  <kkosako0@gmail.com>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
~~~

(The header of `unicode_property_data.c` itself reads "Copyright (c) 2016-2024 K.Kosako, All rights reserved" with
the same two conditions and disclaimer.)

The data of the ranges comes from the Unicode Character Database, which is under the Unicode License V3.
Its notice, as distributed with the Rust package `unicode-ident` 1.0.27 (also in the head of `unicode.rs`):

~~~text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
~~~
<!-- licence-bundle: end -->

### 2.2 Test data derived from the safetensors project

Files `crates/easylabs-weights/tests/header.rs`, `write.rs` and `checksum.rs` contain byte sequences that the upstream tests of
https://github.com/huggingface/safetensors expect (`test_serialization`, `test_serialization_forced_alignement`, `test_empty`).
The package `safetensors` (0.3.3 and 0.8.0) states the licence Apache-2.0 and ships a `LICENSE` file.
These sequences are test inputs only; they are not part of a built program.

### 2.3 Published token ids

`crates/easylabs-tokenizer/tests/hf_real.rs` and `crates/easylabs-tokenizer/tests/data/hf-published/` contain 356 token ids that these public pages print as the output of the tokenizers of SmolLM2 and Qwen3.5:
https://github.com/huggingface/trl/issues/6361, https://huggingface.co/AXERA-TECH/SmolLM2-360M-Instruct,
https://github.com/oumi-ai/oumi/issues/1369, https://debuggercafe.com/fine-tuning-smollm2/ and https://github.com/paiml/aprender/issues/4004.
Only the numbers are kept, not the text of the pages. They are test inputs only and not part of a built program.

### 2.4 One sentence of the chat template of SmolLM2

`crates/easylabs-tokenizer/src/hf/chat.rs` writes a conversation the way the chat templates of SmolLM2 and Qwen3.5 do. It holds one sentence of the template of https://huggingface.co/HuggingFaceTB/SmolLM2-135M-Instruct (Apache-2.0): the system prompt the template adds to a conversation that has none.
The templates themselves are not included.

### 2.5 The Rust standard library

<!-- licence-bundle: begin easylabs-worker -->
Every program of EasyLabs also holds the Rust standard library. It comes with the Rust toolchain, so `Cargo.lock` does not name it.
Rust says in `COPYRIGHT-library.html` of the toolchain 1.99.1: "Except as otherwise noted (below and/or in individual files), the
Rust Standard Library is licensed under the Apache License, Version 2.0 or the MIT license, at your option." The copyright holders it
names there for what these programs hold:

- the library: The Rust Project Developers (see https://thanks.rust-lang.org)
- `library/backtrace` as well: 2014 Alex Crichton
- `library/std/src/sync/mpmc` as well: 2019 The Crossbeam Project Developers
- the tables in `library/core/src/unicode`: 1991-2024 Unicode, Inc, under the Unicode License V3; its text stands
  above, with the tables of `easylabs-tokenizer`

The library is built with a few packages of crates.io, such as `hashbrown`, `memchr` and `rustc-demangle`. They stand in section 4 as
well, partly in another version, under the same licences. EasyLabs uses the library under the MIT licence:

~~~text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
~~~
<!-- licence-bundle: end -->

### 2.6 Packages that only the worker for Linux holds

<!-- licence-bundle: begin easylabs-worker -->
The packages for Windows and macOS also bring the worker for another machine with Linux (`remote/linux-x86_64/easylabs-worker`). Section 4
names what the programs for Windows hold. The worker for Linux holds two more packages of crates.io, both under the MIT licence.

`dlib` 0.5.3 (https://crates.io/crates/dlib/0.5.3), from its file `LICENSE.txt`:

~~~text
Copyright (c) 2015 Victor Berger

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
~~~

`wayland-sys` 0.31.11 (https://crates.io/crates/wayland-sys/0.31.11), from its file `LICENSE.txt`:

~~~text
Copyright (c) 2015 Elinor Berger

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
~~~
<!-- licence-bundle: end -->

### 2.7 The runtime of MinGW-w64

<!-- licence-bundle: begin easylabs-worker -->
The programs for Windows are built with the GNU toolchain of Rust. It links parts of the MinGW-w64 runtime and of its library
winpthreads into every program. Their notices, from the files `COPYING.MinGW-w64-runtime.txt` and
`mingw-w64-libraries/winpthreads/COPYING` of https://github.com/mingw-w64/mingw-w64:

~~~text
MinGW-w64 runtime licensing
***************************

This program or library was built using MinGW-w64 and statically
linked against the MinGW-w64 runtime. Some parts of the runtime
are under licenses which require that the copyright and license
notices are included when distributing the code in binary form.
These notices are listed below.


========================
Overall copyright notice
========================

Copyright (c) 2009, 2010, 2011, 2012, 2013 by the mingw-w64 project

This license has been certified as open source. It has also been designated
as GPL compatible by the Free Software Foundation (FSF).

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

   1. Redistributions in source code must retain the accompanying copyright
      notice, this list of conditions, and the following disclaimer.
   2. Redistributions in binary form must reproduce the accompanying
      copyright notice, this list of conditions, and the following disclaimer
      in the documentation and/or other materials provided with the
      distribution.
   3. Names of the copyright holders must not be used to endorse or promote
      products derived from this software without prior written permission
      from the copyright holders.
   4. The right to distribute this software or to use it for any purpose does
      not give you the right to use Servicemarks (sm) or Trademarks (tm) of
      the copyright holders.  Use of them is covered by separate agreement
      with the copyright holders.
   5. If any files are modified, you must cause the modified files to carry
      prominent notices stating that you changed the files and the date of
      any change.

Disclaimer

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS ``AS IS'' AND ANY EXPRESSED
OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO
EVENT SHALL THE COPYRIGHT HOLDERS BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA,
OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE,
EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

========================================
getopt, getopt_long, and getop_long_only
========================================

Copyright (c) 2002 Todd C. Miller <Todd.Miller@courtesan.com>

Permission to use, copy, modify, and distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

Sponsored in part by the Defense Advanced Research Projects
Agency (DARPA) and Air Force Research Laboratory, Air Force
Materiel Command, USAF, under agreement number F39502-99-1-0512.

        *       *       *       *       *       *       *

Copyright (c) 2000 The NetBSD Foundation, Inc.
All rights reserved.

This code is derived from software contributed to The NetBSD Foundation
by Dieter Baron and Thomas Klausner.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
 1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
 2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE NETBSD FOUNDATION, INC. AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE FOUNDATION OR CONTRIBUTORS
BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.


===============================================================
gdtoa: Converting between IEEE floating point numbers and ASCII
===============================================================

The author of this software is David M. Gay.

Copyright (C) 1997, 1998, 1999, 2000, 2001 by Lucent Technologies
All Rights Reserved

Permission to use, copy, modify, and distribute this software and
its documentation for any purpose and without fee is hereby
granted, provided that the above copyright notice appear in all
copies and that both that the copyright notice and this
permission notice and warranty disclaimer appear in supporting
documentation, and that the name of Lucent or any of its entities
not be used in advertising or publicity pertaining to
distribution of the software without specific, written prior
permission.

LUCENT DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE,
INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS.
IN NO EVENT SHALL LUCENT OR ANY OF ITS ENTITIES BE LIABLE FOR ANY
SPECIAL, INDIRECT OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER
IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.

        *       *       *       *       *       *       *

The author of this software is David M. Gay.

Copyright (C) 2005 by David M. Gay
All Rights Reserved

Permission to use, copy, modify, and distribute this software and its
documentation for any purpose and without fee is hereby granted,
provided that the above copyright notice appear in all copies and that
both that the copyright notice and this permission notice and warranty
disclaimer appear in supporting documentation, and that the name of
the author or any of his current or former employers not be used in
advertising or publicity pertaining to distribution of the software
without specific, written prior permission.

THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE,
INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS.  IN
NO EVENT SHALL THE AUTHOR OR ANY OF HIS CURRENT OR FORMER EMPLOYERS BE
LIABLE FOR ANY SPECIAL, INDIRECT OR CONSEQUENTIAL DAMAGES OR ANY
DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS
SOFTWARE.

        *       *       *       *       *       *       *

The author of this software is David M. Gay.

Copyright (C) 2004 by David M. Gay.
All Rights Reserved
Based on material in the rest of /netlib/fp/gdota.tar.gz,
which is copyright (C) 1998, 2000 by Lucent Technologies.

Permission to use, copy, modify, and distribute this software and
its documentation for any purpose and without fee is hereby
granted, provided that the above copyright notice appear in all
copies and that both that the copyright notice and this
permission notice and warranty disclaimer appear in supporting
documentation, and that the name of Lucent or any of its entities
not be used in advertising or publicity pertaining to
distribution of the software without specific, written prior
permission.

LUCENT DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE,
INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS.
IN NO EVENT SHALL LUCENT OR ANY OF ITS ENTITIES BE LIABLE FOR ANY
SPECIAL, INDIRECT OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER
IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.


=========================
Parts of the math library
=========================

Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.

Developed at SunSoft, a Sun Microsystems, Inc. business.
Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.

        *       *       *       *       *       *       *

Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.

Developed at SunPro, a Sun Microsystems, Inc. business.
Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.

        *       *       *       *       *       *       *

FIXME: Cephes math lib
Copyright (C) 1984-1998 Stephen L. Moshier

It sounds vague, but as to be found at
<http://lists.debian.org/debian-legal/2004/12/msg00295.html>, it gives an
impression that the author could be willing to give an explicit
permission to distribute those files e.g. under a BSD style license. So
probably there is no problem here, although it could be good to get a
permission from the author and then add a license into the Cephes files
in MinGW runtime. At least on follow-up it is marked that debian sees the
version a-like BSD one. As MinGW.org (where those cephes parts are coming
from) distributes them now over 6 years, it should be fine.

=================================================
Some string, memory and time conversion functions
=================================================

Copyright © 2005-2020 Rich Felker, et al.

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

===================================
Headers and IDLs imported from Wine
===================================

Some header and IDL files were imported from the Wine project. These files
are prominent maked in source. Their copyright belongs to contributors and
they are distributed under LGPL license.

Disclaimer

This library is free software; you can redistribute it and/or
modify it under the terms of the GNU Lesser General Public
License as published by the Free Software Foundation; either
version 2.1 of the License, or (at your option) any later version.

This library is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
Lesser General Public License for more details.
~~~

~~~text
Copyright (c) 2011 mingw-w64 project

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the "Software"),
to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.


/*
 * Parts of this library are derived by:
 *
 * Posix Threads library for Microsoft Windows
 *
 * Use at own risk, there is no implied warranty to this code.
 * It uses undocumented features of Microsoft Windows that can change
 * at any time in the future.
 *
 * (C) 2010 Lockless Inc.
 * All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without modification,
 * are permitted provided that the following conditions are met:
 *
 *
 *  * Redistributions of source code must retain the above copyright notice,
 *    this list of conditions and the following disclaimer.
 *  * Redistributions in binary form must reproduce the above copyright notice,
 *    this list of conditions and the following disclaimer in the documentation
 *    and/or other materials provided with the distribution.
 *  * Neither the name of Lockless Inc. nor the names of its contributors may be
 *    used to endorse or promote products derived from this software without
 *    specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AN
 * ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
 * WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
 * IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT,
 * INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING,
 * BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
 * LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE
 * OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED
 * OF THE POSSIBILITY OF SUCH DAMAGE.
 */
~~~
<!-- licence-bundle: end -->

### 2.8 OpenSSL in the programs for Linux

<!-- licence-bundle: begin easylabs-gui -->
The window and the command line for Linux hold OpenSSL 3.0.2 (https://www.openssl.org), as Ubuntu 22.04 publishes it with its own
corrections (https://launchpad.net/ubuntu/jammy/+source/openssl). The programs for Windows and macOS encrypt with what the system brings.
OpenSSL is licensed under the Apache License 2.0; its text stands among the licence texts of `THIRD-PARTY-LICENSES.txt`. Its notice:

~~~text
Copyright (c) 1998-2022 The OpenSSL Project

Copyright (c) 1995-1998 Eric A. Young, Tim J. Hudson

All rights reserved.
~~~
<!-- licence-bundle: end -->

## 3. Notices and licence texts that come inside the packages

Read from the package folders in the local cargo cache. Packages usually do not carry their own copyright line in a separate file; 136 of the 879 package folders contain no `LICENSE*`, `LICENCE*`, `COPYING*` or `UNLICENSE` file at all (the licence is then only the `license` field in section 4).

### 3.1 Packages that ship a NOTICE file (all that exist)

| Package | File | Content (short) |
|---|---|---|
| pliron 0.19.0, pliron-derive 0.19.0, pliron-llvm 0.19.0 | `NOTICE` | "pliron: Programming Languages Intermediate RepresentatiON. Copyright 2022-2026 Vaivaswatha Nagaraj and pliron contributors, https://github.com/pliron-org/pliron. Licensed under the Apache License, Version 2.0." |
| shuttle 0.8.1 | `NOTICE` | "Shuttle. Copyright Amazon.com, Inc. or its affiliates. All Rights Reserved." (Apache-2.0) |
| cfg_aliases 0.2.2 | `NOTICES.md` | States that the macro uses code of `tectonic_cfg_support` (https://github.com/tectonic-typesetting/tectonic), which is under the MIT License; the package gives the MIT permission text but no copyright line. |

When binaries that contain these packages are passed on, the Apache-2.0 NOTICE content above has to be passed on with them (Apache-2.0 section 4(d)).

### 3.2 Packages with more than the licence field

- **aws-lc-sys 0.48.0** (`ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND ...`): its `LICENSE` explains that AWS-LC is a fork of BoringSSL, itself a fork of OpenSSL. New AWS-LC files: Apache-2.0 OR ISC (Copyright Amazon.com, Inc. or its affiliates). BoringSSL-derived: ISC (Copyright (c) 2014-2024 Google Inc.; additional ISC contributions by Brian Smith 2016, Robert Nagy 2022, Arm Ltd 2020) and newer BoringSSL code Apache-2.0 (Copyright (c) 2025-2026 Google Inc.). OpenSSL-derived code: Apache-2.0 (Copyright (c) 1998-2011 The OpenSSL Project; Copyright (c) 1995-1998 Eric Young; contributions from Sun Microsystems 2002, Nokia 2005, Intel Corporation 2012-2021). mlkem-native and mldsa-native: Apache-2.0 OR ISC OR MIT (Copyright (c) The mlkem-native / mldsa-native project authors). Fiat Cryptography (`aws-lc/third_party/fiat`): MIT, Copyright (c) 2015-2020 the fiat-crypto authors. Copies: `LICENSE` and `aws-lc/third_party/fiat/LICENSE` in the package.
- **zstd-sys 2.2.0+zstd.1.6.0**: the Rust wrapper is BSD-3-Clause, Copyright (c) 2026 Alexandre Bury (`LICENSE`, plus `LICENSE.BSD-2-Clause` and `LICENSE.BSD-3-Clause`). The bundled Zstandard C library is "BSD License, Copyright (c) Meta Platforms, Inc. and affiliates" (`zstd/LICENSE`); the package also carries `zstd/COPYING` (GPL v2), because Zstandard is offered under BSD or GPL-2.0 alike. EasyLabs uses it under the BSD licence.
- **webpki-roots 0.26.11 and 1.0.12** (`CDLA-Permissive-2.0`): `LICENSE` is the Community Data License Agreement - Permissive 2.0. Data may be shared with or without changes as long as the text of this agreement is shared with the data (section 2.1); there are no restrictions on results (section 3). The README says the data is Mozilla's root certificates from the Common CA Database (CCADB), used under the CCADB Data Usage Terms.
- **self_cell 1.3.0**: README: "dual licensed under the Apache License Version 2.0 OR GNU General Public License Version 2.0"; both texts ship. EasyLabs uses it under Apache-2.0.
- **MPL-2.0 packages** (buildid 1.1.0, colored 2.2.0 and 3.1.1, option-ext 0.2.0, smartstring 1.0.1): MPL-2.0 text ships in `colored` (`LICENSE`), `option-ext` (`LICENSE.txt`) and `smartstring` (`LICENCE.md`); `buildid` ships no licence file. The source of these packages is published on crates.io.
- **cfg_block 0.1.1**: no `license` field; `license-file` = `LICENSE`: "Copyright 2022 Trevor Gross. Licensed under the Apache License, Version 2.0".
- **libfuzzer-sys 0.4.13** (`(MIT OR Apache-2.0) AND NCSA`): the package README says all files in its `libfuzzer` directory are licensed NCSA; the package ships `LICENSE-MIT` and `LICENSE-APACHE` but no NCSA text.
- **rustc_apfloat 0.2.3+llvm-462a31f5a5ab** (`Apache-2.0 WITH LLVM-exception`): `LICENSE-DETAILS.md` explains that the crate began as a port of LLVM's APFloat/APInt code, which was then under the University of Illinois/NCSA licence, and that LLVM has been relicensed to Apache-2.0 with LLVM exception.
- **r-efi 5.3.0 and 7.2.0** (`MIT OR Apache-2.0 OR LGPL-2.1-or-later`): a choice of three; EasyLabs uses MIT or Apache-2.0. The packages ship no licence files.
- **adler2 2.0.1** (`0BSD OR MIT OR Apache-2.0`, files `LICENSE-0BSD`: Copyright (C) Jonas Schievink) and **dunce 1.0.5** (`CC0-1.0 OR MIT-0 OR Apache-2.0`, `LICENSE` is the CC0 text): no conditions beyond those of the chosen licence.

## 4. Rust packages

Every package from crates.io in `Cargo.lock`, for every platform, with the licence its manifest
states and whether it is built into the Windows programs. Generated; do not edit by hand.

<!-- publish-check: rust-packages begin -->
| Name | Version | Licence (as stated in the package) | In the Windows programs |
|---|---|---|---|
| accesskit | 0.25.2 | MIT OR Apache-2.0 | yes |
| accesskit_atspi_common | 0.21.2 | MIT OR Apache-2.0 | no |
| accesskit_consumer | 0.39.3 | MIT OR Apache-2.0 | yes |
| accesskit_ios | 0.3.0 | MIT OR Apache-2.0 | no |
| accesskit_macos | 0.27.3 | MIT OR Apache-2.0 | no |
| accesskit_unix | 0.24.2 | MIT OR Apache-2.0 | no |
| accesskit_windows | 0.35.3 | MIT OR Apache-2.0 | yes |
| accesskit_winit | 0.34.3 | Apache-2.0 | yes |
| addr2line | 0.27.1 | Apache-2.0 OR MIT | yes |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | yes |
| aead | 0.5.2 | MIT OR Apache-2.0 | no |
| aegis | 0.9.22 | MIT | no |
| aes | 0.8.4 | MIT OR Apache-2.0 | no |
| aes-gcm | 0.10.3 | Apache-2.0 OR MIT | no |
| ahash | 0.8.17 | MIT OR Apache-2.0 | yes |
| aho-corasick | 1.1.5 | Unlicense OR MIT | yes |
| aligned | 0.4.3 | MIT OR Apache-2.0 | no |
| aligned-vec | 0.6.4 | MIT | no |
| allocator-api2 | 0.2.22 | MIT OR Apache-2.0 | yes |
| allocator-api2 | 0.4.0 | MIT OR Apache-2.0 | no |
| android-activity | 0.6.1 | MIT OR Apache-2.0 | no |
| android-properties | 0.2.2 | MIT | no |
| android_system_properties | 0.1.6 | MIT OR Apache-2.0 | no |
| antithesis_sdk | 0.3.0 | MIT | no |
| anyhow | 1.0.105 | MIT OR Apache-2.0 | no |
| arbitrary | 1.5.0 | MIT OR Apache-2.0 | no |
| arboard | 3.7.0 | MIT OR Apache-2.0 | yes |
| arc-swap | 1.9.5 | MIT OR Apache-2.0 | no |
| arg_enum_proc_macro | 0.3.4 | MIT | no |
| aristo | 0.4.1 | MIT | no |
| aristo-macros | 0.4.1 | MIT | no |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 | yes |
| as-raw-xcb-connection | 1.0.1 | MIT OR Apache-2.0 | no |
| as-slice | 0.2.1 | MIT OR Apache-2.0 | no |
| ash | 0.38.0+1.3.281 | MIT OR Apache-2.0 | yes |
| assoc | 0.1.3 | MIT | no |
| async-broadcast | 0.7.2 | MIT OR Apache-2.0 | no |
| async-channel | 2.5.0 | Apache-2.0 OR MIT | yes |
| async-executor | 1.14.1 | Apache-2.0 OR MIT | no |
| async-io | 2.6.0 | Apache-2.0 OR MIT | no |
| async-lock | 3.5.0 | Apache-2.0 OR MIT | no |
| async-process | 2.6.0 | Apache-2.0 OR MIT | no |
| async-recursion | 1.2.0 | MIT OR Apache-2.0 | no |
| async-signal | 0.2.15 | Apache-2.0 OR MIT | no |
| async-task | 4.8.0 | Apache-2.0 OR MIT | no |
| async-trait | 0.1.92 | MIT OR Apache-2.0 | no |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | no |
| atomic_float | 1.1.0 | Apache-2.0 OR MIT OR Unlicense | no |
| atspi | 0.29.0 | Apache-2.0 OR MIT | no |
| atspi-common | 0.13.0 | Apache-2.0 OR MIT | no |
| atspi-proxies | 0.13.0 | Apache-2.0 OR MIT | no |
| autocfg | 1.5.2 | Apache-2.0 OR MIT | yes |
| av-scenechange | 0.14.1 | MIT | no |
| av1-grain | 0.2.5 | BSD-2-Clause | no |
| avif-serialize | 0.8.9 | BSD-3-Clause | no |
| awint | 0.19.0 | MIT OR Apache-2.0 | yes |
| awint_core | 0.19.0 | MIT OR Apache-2.0 | yes |
| awint_dag | 0.19.0 | MIT OR Apache-2.0 | no |
| awint_ext | 0.19.0 | MIT OR Apache-2.0 | yes |
| awint_internals | 0.19.0 | MIT OR Apache-2.0 | yes |
| awint_macro_internals | 0.19.0 | MIT OR Apache-2.0 | yes |
| awint_macros | 0.19.0 | MIT OR Apache-2.0 | yes |
| aws-lc-rs | 1.20.0 | ISC AND (Apache-2.0 OR ISC) | no |
| aws-lc-sys | 0.48.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | no |
| backtrace | 0.3.77 | MIT OR Apache-2.0 | yes |
| base64 | 0.22.1 | MIT OR Apache-2.0 | no |
| base64 | 0.23.1 | MIT OR Apache-2.0 | yes |
| base64ct | 1.8.3 | Apache-2.0 OR MIT | yes |
| bigdecimal | 0.4.11 | MIT/Apache-2.0 | no |
| bindgen | 0.69.5 | BSD-3-Clause | no |
| bit-set | 0.10.0 | Apache-2.0 OR MIT | yes |
| bit-vec | 0.9.1 | Apache-2.0 OR MIT | yes |
| bit_field | 0.10.4 | MIT OR Apache-2.0 | no |
| bitflags | 1.3.2 | MIT/Apache-2.0 | no |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | yes |
| bitstream-io | 4.10.0 | MIT/Apache-2.0 | no |
| bitvec | 1.1.1 | MIT | no |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 | yes |
| block-buffer | 0.12.3 | MIT OR Apache-2.0 | yes |
| block2 | 0.5.1 | MIT | no |
| block2 | 0.6.2 | MIT | no |
| blocking | 1.7.0 | Apache-2.0 OR MIT | no |
| bon | 3.11.0 | MIT OR Apache-2.0 | no |
| bon-macros | 3.11.0 | MIT OR Apache-2.0 | no |
| branches | 0.4.6 | MIT | no |
| buildid | 1.1.0 | MPL-2.0 | yes |
| built | 0.8.1 | MIT | no |
| bumpalo | 3.20.4 | MIT OR Apache-2.0 | yes |
| burn | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-autodiff | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-backend | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-backend-extension | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-core | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-cpu | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-cubecl | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-cubecl-fusion | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-cuda | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-derive | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-dispatch | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-einsum | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-flex | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-fusion | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-ir | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-linalg | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-ndarray | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-nn | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-optim | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-pack | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-rocm | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-signal | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-std | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-store | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-tch | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-tensor | 0.22.1 | MIT OR Apache-2.0 | yes |
| burn-vision | 0.22.1 | MIT OR Apache-2.0 | no |
| burn-wgpu | 0.22.1 | MIT OR Apache-2.0 | yes |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | yes |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT | yes |
| byteorder | 1.5.1 | Unlicense OR MIT | yes |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | yes |
| bytes | 1.12.2 | MIT | yes |
| bzip2 | 0.4.4 | MIT/Apache-2.0 | no |
| bzip2-sys | 0.1.13+1.0.8 | MIT/Apache-2.0 | no |
| calloop | 0.13.0 | MIT | no |
| calloop | 0.14.5 | MIT | no |
| calloop-wayland-source | 0.3.0 | MIT | no |
| calloop-wayland-source | 0.4.1 | MIT | no |
| castaway | 0.2.4 | MIT | no |
| cc | 1.14.0 | MIT OR Apache-2.0 | no |
| cexpr | 0.6.0 | Apache-2.0/MIT | no |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | yes |
| cfg_aliases | 0.2.2 | MIT | yes |
| cfg_block | 0.1.1 | license-file: LICENSE | no |
| cgl | 0.3.2 | MIT / Apache-2.0 | no |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | yes |
| chrono | 0.4.46 | MIT OR Apache-2.0 | no |
| ciborium | 0.2.2 | Apache-2.0 | yes |
| ciborium-io | 0.2.2 | Apache-2.0 | yes |
| ciborium-ll | 0.2.2 | Apache-2.0 | yes |
| cipher | 0.4.4 | MIT OR Apache-2.0 | no |
| clang-sys | 1.9.1 | Apache-2.0 | no |
| clipboard-win | 5.5.0 | BSL-1.0 | yes |
| cmake | 0.1.58 | MIT OR Apache-2.0 | no |
| codespan-reporting | 0.13.1 | Apache-2.0 | yes |
| color | 0.3.3 | Apache-2.0 OR MIT | yes |
| color_quant | 1.1.0 | MIT | no |
| colored | 2.2.0 | MPL-2.0 | no |
| colored | 3.1.1 | MPL-2.0 | yes |
| combine | 4.6.10 | MIT | yes |
| compact_str | 0.10.0 | MIT | no |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT | yes |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | yes |
| const-random | 0.1.20 | MIT OR Apache-2.0 | yes |
| const-random-macro | 0.1.18 | MIT OR Apache-2.0 | yes |
| const_fn | 0.4.12 | Apache-2.0 OR MIT | yes |
| constant_time_eq | 0.1.5 | CC0-1.0 | no |
| constcat | 0.6.1 | MIT OR Apache-2.0 | no |
| convert_case | 0.10.0 | MIT | yes |
| convert_case | 0.11.0 | MIT | yes |
| core-foundation | 0.10.1 | MIT OR Apache-2.0 | no |
| core-foundation | 0.9.4 | MIT OR Apache-2.0 | no |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 | no |
| core-graphics | 0.23.2 | MIT OR Apache-2.0 | no |
| core-graphics-types | 0.1.3 | MIT OR Apache-2.0 | no |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 | yes |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | yes |
| crc32c | 0.6.9 | MIT OR Apache-2.0 | no |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | yes |
| critical-section | 1.2.0 | MIT OR Apache-2.0 | yes |
| crossbeam-channel | 0.5.17 | MIT OR Apache-2.0 | no |
| crossbeam-deque | 0.8.8 | MIT OR Apache-2.0 | no |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 | no |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | yes |
| crunchy | 0.2.4 | MIT | yes |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 | yes |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | yes |
| ctr | 0.9.2 | MIT OR Apache-2.0 | no |
| cubecl | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-common | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-core | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-cpp | 0.11.4 | MIT OR Apache-2.0 | no |
| cubecl-cpu | 0.11.4 | MIT OR Apache-2.0 | no |
| cubecl-cuda | 0.11.4 | MIT OR Apache-2.0 | no |
| cubecl-environment | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-hip | 0.11.4 | MIT OR Apache-2.0 | no |
| cubecl-hip-sys | 7.14.6085002 | MIT OR Apache-2.0 | no |
| cubecl-ir | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-llvm | 0.11.4 | MIT OR Apache-2.0 | no |
| cubecl-macros | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-macros-internal | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-metal | 0.11.4 | MIT OR Apache-2.0 | no |
| cubecl-monitoring | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-opt | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-runtime | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-server | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-spirv | 0.11.4 | MIT OR Apache-2.0 | no |
| cubecl-std | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-wgpu | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubecl-zspace | 0.11.4 | MIT OR Apache-2.0 | yes |
| cubek | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-attention | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-convolution | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-fft | 0.3.1 | MIT OR Apache-2.0 | no |
| cubek-interpolate | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-matmul | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-pool | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-quant | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-random | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-reduce | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-std | 0.3.1 | MIT OR Apache-2.0 | yes |
| cubek-tile | 0.3.1 | MIT OR Apache-2.0 | yes |
| cudarc | 0.19.10 | MIT OR Apache-2.0 | no |
| cursor-icon | 1.2.0 | MIT OR Apache-2.0 OR Zlib | yes |
| darling | 0.20.11 | MIT | no |
| darling | 0.21.3 | MIT | yes |
| darling | 0.24.1 | MIT | yes |
| darling_core | 0.20.11 | MIT | no |
| darling_core | 0.21.3 | MIT | yes |
| darling_core | 0.24.1 | MIT | yes |
| darling_macro | 0.20.11 | MIT | no |
| darling_macro | 0.21.3 | MIT | yes |
| darling_macro | 0.24.1 | MIT | yes |
| data-encoding | 2.11.1 | MIT | yes |
| der | 0.8.3 | Apache-2.0 OR MIT | yes |
| deranged | 0.5.9 | MIT OR Apache-2.0 | no |
| derive-new | 0.7.0 | MIT | yes |
| derive_more | 2.1.1 | MIT | yes |
| derive_more-impl | 2.1.1 | MIT | yes |
| dify | 0.8.0 | MIT | no |
| digest | 0.10.7 | MIT OR Apache-2.0 | yes |
| digest | 0.11.3 | MIT OR Apache-2.0 | yes |
| dirs | 6.0.0 | MIT OR Apache-2.0 | no |
| dirs-sys | 0.5.0 | MIT OR Apache-2.0 | no |
| dispatch | 0.2.0 | MIT | no |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT | no |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | no |
| dlib | 0.5.3 | MIT | no |
| document-features | 0.2.12 | MIT OR Apache-2.0 | yes |
| downcast-rs | 1.2.1 | MIT/Apache-2.0 | no |
| downcast-rs | 2.0.2 | MIT OR Apache-2.0 | yes |
| dpi | 0.1.2 | Apache-2.0 AND MIT | yes |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | no |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 | yes |
| dyn-stack | 0.13.2 | MIT | yes |
| dyn-stack-macros | 0.1.3 | MIT | yes |
| ecolor | 0.37.0 | MIT OR Apache-2.0 | yes |
| eframe | 0.37.0 | MIT OR Apache-2.0 | yes |
| egui | 0.37.0 | MIT OR Apache-2.0 | yes |
| egui-wgpu | 0.37.0 | MIT OR Apache-2.0 | yes |
| egui-winit | 0.37.0 | MIT OR Apache-2.0 | yes |
| egui_glow | 0.37.0 | MIT OR Apache-2.0 | no |
| egui_kittest | 0.37.0 | MIT OR Apache-2.0 | no |
| egui_tiles | 0.18.0 | MIT OR Apache-2.0 | yes |
| either | 1.19.0 | MIT OR Apache-2.0 | yes |
| emath | 0.37.0 | MIT OR Apache-2.0 | yes |
| embassy-futures | 0.1.2 | MIT OR Apache-2.0 | yes |
| embassy-time | 0.5.1 | MIT OR Apache-2.0 | no |
| embassy-time-driver | 0.2.2 | MIT OR Apache-2.0 | no |
| embedded-hal | 0.2.7 | MIT OR Apache-2.0 | no |
| embedded-hal | 1.0.0 | MIT OR Apache-2.0 | no |
| embedded-hal-async | 1.0.0 | MIT OR Apache-2.0 | no |
| endi | 1.1.1 | MIT | no |
| enum-as-inner | 0.6.1 | MIT/Apache-2.0 | no |
| enumflags2 | 0.7.12 | MIT OR Apache-2.0 | no |
| enumflags2_derive | 0.7.12 | MIT OR Apache-2.0 | no |
| enumn | 0.1.14 | MIT OR Apache-2.0 | yes |
| enumset | 1.1.15 | MIT/Apache-2.0 | yes |
| enumset_derive | 0.15.1 | MIT/Apache-2.0 | yes |
| env_filter | 2.1.0 | MIT OR Apache-2.0 | no |
| env_logger | 0.11.13 | MIT OR Apache-2.0 | no |
| epaint | 0.37.0 | MIT OR Apache-2.0 | yes |
| epaint_default_fonts | 0.37.0 | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | yes |
| equator | 0.4.2 | MIT | no |
| equator-macro | 0.4.2 | MIT | no |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | yes |
| errno | 0.3.15 | MIT OR Apache-2.0 | no |
| error-code | 3.4.0 | BSL-1.0 | yes |
| etcetera | 0.11.0 | MIT OR Apache-2.0 | yes |
| euclid | 0.22.14 | MIT OR Apache-2.0 | yes |
| event-listener | 5.4.2 | Apache-2.0 OR MIT | yes |
| event-listener-strategy | 0.5.4 | Apache-2.0 OR MIT | yes |
| exr | 1.74.3 | BSD-3-Clause | no |
| fallible-iterator | 0.3.0 | MIT/Apache-2.0 | no |
| fastbloom | 0.14.1 | MIT OR Apache-2.0 | no |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | yes |
| fax | 0.2.7 | MIT | no |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | yes |
| fearless_simd | 0.4.1 | Apache-2.0 OR MIT | yes |
| filetime | 0.2.30 | MIT/Apache-2.0 | no |
| find-msvc-tools | 0.1.18 | MIT OR Apache-2.0 | no |
| fixedbitset | 0.5.7 | MIT OR Apache-2.0 | no |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | yes |
| float-ord | 0.3.2 | MIT / Apache-2.0 | yes |
| float4 | 0.2.0 | MIT | yes |
| float8 | 0.7.0 | MIT | yes |
| fnv | 1.0.7 | Apache-2.0 / MIT | yes |
| foldhash | 0.1.5 | Zlib | yes |
| foldhash | 0.2.0 | Zlib | yes |
| font-types | 0.12.7 | MIT OR Apache-2.0 | yes |
| foreign-types | 0.3.2 | MIT/Apache-2.0 | no |
| foreign-types | 0.5.0 | MIT/Apache-2.0 | no |
| foreign-types-macros | 0.2.4 | MIT/Apache-2.0 | no |
| foreign-types-shared | 0.1.1 | MIT/Apache-2.0 | no |
| foreign-types-shared | 0.3.1 | MIT/Apache-2.0 | no |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 | no |
| funty | 2.0.0 | MIT | no |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | yes |
| futures-io | 0.3.34 | MIT OR Apache-2.0 | yes |
| futures-lite | 2.7.0 | Apache-2.0 OR MIT | yes |
| futures-macro | 0.3.34 | MIT OR Apache-2.0 | yes |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | yes |
| futures-util | 0.3.34 | MIT OR Apache-2.0 | yes |
| gemm | 0.19.0 | MIT | yes |
| gemm-c32 | 0.19.0 | MIT | yes |
| gemm-c64 | 0.19.0 | MIT | yes |
| gemm-common | 0.19.0 | MIT | yes |
| gemm-f16 | 0.19.0 | MIT | yes |
| gemm-f32 | 0.19.0 | MIT | yes |
| gemm-f64 | 0.19.0 | MIT | yes |
| genawaiter | 0.99.1 | MIT | no |
| genawaiter-macro | 0.99.1 | MIT/Apache-2.0 | no |
| generator | 0.8.15 | MIT/Apache-2.0 | no |
| generic-array | 0.14.7 | MIT | yes |
| gethostname | 1.0.2 | Apache-2.0 | no |
| getopts | 0.2.24 | MIT OR Apache-2.0 | no |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | no |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | no |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | yes |
| ghash | 0.5.1 | Apache-2.0 OR MIT | no |
| gif | 0.14.2 | MIT OR Apache-2.0 | no |
| gimli | 0.34.1 | MIT OR Apache-2.0 | yes |
| gl_generator | 0.14.0 | Apache-2.0 | yes |
| glifo | 0.3.0 | Apache-2.0 OR MIT | no |
| glob | 0.3.4 | MIT OR Apache-2.0 | no |
| glow | 0.17.0 | MIT OR Apache-2.0 OR Zlib | yes |
| glutin | 0.32.3 | Apache-2.0 | no |
| glutin-winit | 0.5.0 | MIT | no |
| glutin_egl_sys | 0.7.1 | Apache-2.0 | no |
| glutin_wgl_sys | 0.6.1 | Apache-2.0 | yes |
| gpu-allocator | 0.28.0 | MIT OR Apache-2.0 | yes |
| guillotiere | 0.7.0 | MIT/Apache-2.0 | yes |
| half | 2.7.1 | MIT OR Apache-2.0 | yes |
| harfrust | 0.12.0 | MIT | yes |
| hashbrown | 0.13.2 | MIT OR Apache-2.0 | yes |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 | yes |
| hashbrown | 0.16.1 | MIT OR Apache-2.0 | yes |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | yes |
| heck | 0.5.0 | MIT OR Apache-2.0 | no |
| hermit-abi | 0.5.3 | MIT OR Apache-2.0 | no |
| hex | 0.4.3 | MIT OR Apache-2.0 | no |
| hi_sparse_bitset | 0.10.1 | MIT OR Apache-2.0 | yes |
| hi_sparse_bitset | 0.9.0 | MIT OR Apache-2.0 | yes |
| hmac | 0.12.1 | MIT OR Apache-2.0 | no |
| home | 0.5.12 | MIT OR Apache-2.0 | no |
| http | 1.6.0 | MIT OR Apache-2.0 | yes |
| httparse | 1.10.1 | MIT OR Apache-2.0 | yes |
| hybrid-array | 0.4.16 | MIT OR Apache-2.0 | yes |
| iana-time-zone | 0.1.65 | MIT OR Apache-2.0 | no |
| iana-time-zone-haiku | 0.1.2 | MIT OR Apache-2.0 | no |
| icu_collator | 2.4.1 | Unicode-3.0 | no |
| icu_collator_data | 2.4.0 | Unicode-3.0 | no |
| icu_collections | 2.4.0 | Unicode-3.0 | no |
| icu_locale | 2.4.0 | Unicode-3.0 | no |
| icu_locale_core | 2.4.0 | Unicode-3.0 | no |
| icu_locale_data | 2.4.0 | Unicode-3.0 | no |
| icu_locale_fallback | 2.4.0 | Unicode-3.0 | no |
| icu_locale_fallback_data | 2.4.0 | Unicode-3.0 | no |
| icu_normalizer | 2.4.0 | Unicode-3.0 | no |
| icu_normalizer_data | 2.4.0 | Unicode-3.0 | no |
| icu_properties | 2.4.0 | Unicode-3.0 | no |
| icu_properties_data | 2.4.0 | Unicode-3.0 | no |
| icu_provider | 2.4.0 | Unicode-3.0 | no |
| ident_case | 1.0.1 | MIT/Apache-2.0 | yes |
| idna | 1.1.0 | MIT OR Apache-2.0 | no |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT | no |
| image | 0.25.10 | MIT OR Apache-2.0 | yes |
| image-webp | 0.2.5 | MIT OR Apache-2.0 | no |
| imgref | 1.12.3 | CC0-1.0 OR Apache-2.0 | no |
| indexmap | 2.15.0 | Apache-2.0 OR MIT | yes |
| inflections | 1.1.1 | MIT | yes |
| inout | 0.1.4 | MIT OR Apache-2.0 | no |
| internment | 0.8.6 | MIT OR Apache-2.0 | yes |
| interpolate_name | 0.2.4 | MIT | no |
| intrusive-collections | 0.9.7 | Apache-2.0/MIT | no |
| inventory | 0.3.27 | MIT OR Apache-2.0 | no |
| io-uring | 0.7.17 | MIT OR Apache-2.0 | no |
| is-docker | 0.2.0 | MIT | no |
| is-wsl | 0.4.0 | MIT | no |
| itertools | 0.12.1 | MIT OR Apache-2.0 | no |
| itertools | 0.14.0 | MIT OR Apache-2.0 | no |
| itertools | 0.15.0 | MIT OR Apache-2.0 | yes |
| itoa | 1.0.19 | MIT OR Apache-2.0 | yes |
| jni | 0.22.4 | MIT OR Apache-2.0 | no |
| jni-macros | 0.22.4 | MIT OR Apache-2.0 | no |
| jni-sys | 0.3.1 | MIT OR Apache-2.0 | no |
| jni-sys | 0.4.1 | MIT OR Apache-2.0 | no |
| jni-sys-macros | 0.4.1 | MIT OR Apache-2.0 | no |
| jobserver | 0.1.36 | MIT OR Apache-2.0 | no |
| js-sys | 0.3.107 | MIT OR Apache-2.0 | yes |
| keyring-core | 1.1.0 | MIT OR Apache-2.0 | yes |
| khronos-egl | 6.0.0 | MIT/Apache-2.0 | yes |
| khronos_api | 3.1.0 | Apache-2.0 | yes |
| kittest | 0.5.0 | MIT OR Apache-2.0 | no |
| kurbo | 0.13.2 | Apache-2.0 OR MIT | yes |
| lazy_static | 1.5.1 | MIT OR Apache-2.0 | no |
| lazycell | 1.3.0 | MIT/Apache-2.0 | no |
| lebe | 0.5.3 | BSD-3-Clause | no |
| libc | 0.2.191 | MIT OR Apache-2.0 | yes |
| libfuzzer-sys | 0.4.13 | (MIT OR Apache-2.0) AND NCSA | no |
| libloading | 0.8.9 | ISC | yes |
| libloading | 0.9.1 | ISC | no |
| liblzma | 0.4.9 | MIT OR Apache-2.0 | no |
| liblzma-sys | 0.4.11 | MIT OR Apache-2.0 | no |
| libm | 0.2.16 | MIT | yes |
| libredox | 0.1.25 | MIT | no |
| linebender_resource_handle | 0.1.1 | Apache-2.0 OR MIT | yes |
| linkme | 0.3.40 | MIT OR Apache-2.0 | yes |
| linkme-impl | 0.3.40 | MIT OR Apache-2.0 | yes |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | no |
| linux-raw-sys | 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | no |
| litemap | 0.8.3 | Unicode-3.0 | no |
| litrs | 1.1.0 | MIT OR Apache-2.0 | yes |
| llvm-sys | 231.0.6 | MIT | no |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | yes |
| log | 0.4.35 | MIT OR Apache-2.0 | yes |
| loom | 0.7.3 | MIT | no |
| loop9 | 0.1.5 | MIT | no |
| macerator | 0.5.2 | MIT OR Apache-2.0 | no |
| macerator-macros | 0.3.2 | MIT OR Apache-2.0 | no |
| matchers | 0.2.0 | MIT | no |
| matrixmultiply | 0.3.11 | MIT/Apache-2.0 | no |
| maybe-rayon | 0.1.1 | MIT | no |
| memchr | 2.8.3 | Unlicense OR MIT | yes |
| memmap2 | 0.9.12 | MIT OR Apache-2.0 | no |
| memoffset | 0.9.1 | MIT | no |
| miette | 7.6.0 | Apache-2.0 | no |
| miette-derive | 7.6.0 | Apache-2.0 | no |
| minimal-lexical | 0.2.1 | MIT/Apache-2.0 | no |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | yes |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | yes |
| moddef | 0.3.0 | MIT | no |
| moxcms | 0.8.2 | BSD-3-Clause OR Apache-2.0 | yes |
| multiversion | 0.8.1 | MIT OR Apache-2.0 | no |
| multiversion-macros | 0.8.1 | MIT OR Apache-2.0 | no |
| mutants | 0.0.3 | MIT | yes |
| naga | 30.0.2 | MIT OR Apache-2.0 | yes |
| naga-types | 30.0.2 | MIT OR Apache-2.0 | yes |
| native-tls | 0.2.18 | MIT OR Apache-2.0 | yes |
| nb | 0.1.3 | MIT OR Apache-2.0 | no |
| nb | 1.1.0 | MIT OR Apache-2.0 | no |
| ndarray | 0.16.1 | MIT OR Apache-2.0 | no |
| ndarray | 0.17.2 | MIT OR Apache-2.0 | no |
| ndk | 0.9.0 | MIT OR Apache-2.0 | no |
| ndk-context | 0.1.1 | MIT OR Apache-2.0 | no |
| ndk-sys | 0.6.0+11769913 | MIT OR Apache-2.0 | no |
| new_debug_unreachable | 1.0.6 | MIT | no |
| no_std_io2 | 0.9.4 | Apache-2.0 OR MIT | no |
| nohash-hasher | 0.2.0 | Apache-2.0 OR MIT | yes |
| nom | 7.1.3 | MIT | no |
| nom | 8.0.0 | MIT | yes |
| noop_proc_macro | 0.3.0 | MIT | no |
| ntapi | 0.4.3 | Apache-2.0 OR MIT | no |
| nu-ansi-term | 0.50.3 | MIT | no |
| num-bigint | 0.4.8 | MIT OR Apache-2.0 | no |
| num-complex | 0.4.6 | MIT OR Apache-2.0 | yes |
| num-conv | 0.2.2 | MIT OR Apache-2.0 | no |
| num-derive | 0.4.2 | MIT OR Apache-2.0 | no |
| num-integer | 0.1.47 | MIT OR Apache-2.0 | yes |
| num-rational | 0.4.2 | MIT OR Apache-2.0 | no |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | yes |
| num_enum | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | no |
| num_enum_derive | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | no |
| nvml-wrapper | 0.13.0 | MIT OR Apache-2.0 | no |
| nvml-wrapper-sys | 0.10.0 | MIT OR Apache-2.0 | no |
| objc-sys | 0.3.5 | MIT | no |
| objc2 | 0.5.3 | MIT | no |
| objc2 | 0.6.5 | MIT | no |
| objc2-app-kit | 0.2.2 | MIT | no |
| objc2-app-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-cloud-kit | 0.2.2 | MIT | no |
| objc2-contacts | 0.2.2 | MIT | no |
| objc2-core-data | 0.2.2 | MIT | no |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-core-image | 0.2.2 | MIT | no |
| objc2-core-location | 0.2.2 | MIT | no |
| objc2-encode | 4.1.0 | MIT | no |
| objc2-foundation | 0.2.2 | MIT | no |
| objc2-foundation | 0.3.2 | MIT | no |
| objc2-io-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-io-surface | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-link-presentation | 0.2.2 | MIT | no |
| objc2-metal | 0.2.2 | MIT | no |
| objc2-metal | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-open-directory | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-quartz-core | 0.2.2 | MIT | no |
| objc2-quartz-core | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-symbols | 0.2.2 | MIT | no |
| objc2-ui-kit | 0.2.2 | MIT | no |
| objc2-ui-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | no |
| objc2-uniform-type-identifiers | 0.2.2 | MIT | no |
| objc2-user-notifications | 0.2.2 | MIT | no |
| object | 0.40.0 | Apache-2.0 OR MIT | yes |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | yes |
| once_vec | 0.4.0 | Apache-2.0 | yes |
| oneshot | 0.2.1 | MIT OR Apache-2.0 | yes |
| opaque-debug | 0.3.1 | MIT OR Apache-2.0 | no |
| open | 5.4.5 | MIT | no |
| openssl | 0.10.83 | Apache-2.0 | no |
| openssl-macros | 0.1.2 | MIT OR Apache-2.0 | no |
| openssl-probe | 0.2.2 | MIT OR Apache-2.0 | no |
| openssl-sys | 0.9.119 | MIT | no |
| option-ext | 0.2.0 | MPL-2.0 | no |
| orbclient | 0.3.55 | MIT | no |
| ordered-float | 5.5.1 | MIT | yes |
| ordered-stream | 0.2.0 | MIT OR Apache-2.0 | no |
| os_pipe | 1.2.3 | MIT | no |
| owo-colors | 3.5.0 | MIT | no |
| pack1 | 1.1.0 | Zlib OR Apache-2.0 OR MIT | no |
| parking | 2.2.1 | Apache-2.0 OR MIT | yes |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | yes |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | yes |
| password-hash | 0.4.2 | MIT OR Apache-2.0 | no |
| paste | 1.0.15 | MIT OR Apache-2.0 | yes |
| pastey | 0.1.1 | MIT OR Apache-2.0 | no |
| pastey | 0.2.3 | MIT OR Apache-2.0 | no |
| pbkdf2 | 0.11.0 | MIT OR Apache-2.0 | no |
| pem-rfc7468 | 1.0.0 | Apache-2.0 OR MIT | yes |
| peniko | 0.6.1 | Apache-2.0 OR MIT | yes |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | yes |
| petgraph | 0.8.3 | MIT OR Apache-2.0 | no |
| phf | 0.14.0 | MIT | no |
| phf_generator | 0.14.0 | MIT | no |
| phf_macros | 0.14.0 | MIT | no |
| phf_shared | 0.14.0 | MIT | no |
| pin-project | 1.1.13 | Apache-2.0 OR MIT | no |
| pin-project-internal | 1.1.13 | Apache-2.0 OR MIT | no |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | yes |
| piper | 0.2.5 | MIT OR Apache-2.0 | no |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | yes |
| plain | 0.2.3 | MIT/Apache-2.0 | no |
| pliron | 0.19.0 | Apache-2.0 | yes |
| pliron-derive | 0.19.0 | Apache-2.0 | yes |
| pliron-llvm | 0.19.0 | Apache-2.0 | no |
| pliron-spirv | 0.16.1+sdk-1.4.357.0 | Apache-2.0 | no |
| png | 0.18.1 | MIT OR Apache-2.0 | yes |
| polling | 3.11.0 | Apache-2.0 OR MIT | no |
| pollster | 0.4.0 | Apache-2.0/MIT | no |
| pollster | 1.0.3 | MIT OR Apache-2.0 | yes |
| polycool | 0.4.0 | MIT OR Apache-2.0 | yes |
| polyval | 0.6.2 | Apache-2.0 OR MIT | no |
| portable-atomic | 1.15.0 | Apache-2.0 OR MIT | yes |
| portable-atomic-util | 0.2.8 | Apache-2.0 OR MIT | no |
| potential_utf | 0.1.6 | Unicode-3.0 | no |
| powerfmt | 0.2.1 | MIT OR Apache-2.0 | no |
| ppv-lite86 | 0.2.21 | MIT OR Apache-2.0 | no |
| presser | 0.3.1 | MIT OR Apache-2.0 | yes |
| prettyplease | 0.2.37 | MIT OR Apache-2.0 | no |
| prettyplease | 0.3.0 | MIT OR Apache-2.0 | yes |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 | no |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | yes |
| profiling | 1.0.18 | MIT OR Apache-2.0 | yes |
| profiling-procmacros | 1.0.18 | MIT OR Apache-2.0 | no |
| prost | 0.14.6 | Apache-2.0 | no |
| prost-derive | 0.14.6 | Apache-2.0 | no |
| pulp | 0.22.3 | MIT | yes |
| pulp-wasm-simd-flag | 0.1.1 | MIT | yes |
| pxfm | 0.2.2 | BSD-3-Clause OR Apache-2.0 | yes |
| qoi | 0.4.1 | MIT/Apache-2.0 | no |
| quick-error | 2.0.1 | MIT/Apache-2.0 | no |
| quick-xml | 0.41.0 | MIT | no |
| quote | 1.0.47 | MIT OR Apache-2.0 | yes |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | no |
| r-efi | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | yes |
| radium | 0.7.0 | MIT | no |
| rand | 0.10.5 | MIT OR Apache-2.0 | yes |
| rand | 0.8.8 | MIT OR Apache-2.0 | no |
| rand | 0.9.5 | MIT OR Apache-2.0 | no |
| rand_chacha | 0.3.1 | MIT OR Apache-2.0 | no |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 | no |
| rand_core | 0.10.1 | MIT OR Apache-2.0 | yes |
| rand_core | 0.6.4 | MIT OR Apache-2.0 | no |
| rand_core | 0.9.5 | MIT OR Apache-2.0 | no |
| rand_distr | 0.6.0 | MIT OR Apache-2.0 | yes |
| rand_pcg | 0.3.1 | MIT OR Apache-2.0 | no |
| range-alloc | 0.1.5 | MIT OR Apache-2.0 | yes |
| rapidhash | 4.5.1 | MIT OR Apache-2.0 | no |
| rav1e | 0.8.1 | BSD-2-Clause | no |
| ravif | 0.13.0 | BSD-3-Clause | no |
| raw-cpuid | 11.6.0 | MIT | yes |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | yes |
| raw-window-metal | 1.1.0 | MIT OR Apache-2.0 | no |
| rawpointer | 0.2.1 | MIT/Apache-2.0 | no |
| rayon | 1.12.0 | MIT OR Apache-2.0 | no |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 | no |
| read-fonts | 0.41.0 | MIT OR Apache-2.0 | yes |
| reborrow | 0.5.5 | MIT | yes |
| recasting | 0.2.3 | MIT OR Apache-2.0 | yes |
| redox_syscall | 0.4.1 | MIT | no |
| redox_syscall | 0.5.18 | MIT | no |
| redox_syscall | 0.9.5 | MIT | no |
| redox_users | 0.5.3 | MIT | no |
| regex | 1.13.2 | MIT OR Apache-2.0 | yes |
| regex-automata | 0.4.19 | MIT OR Apache-2.0 | yes |
| regex-lite | 0.1.9 | MIT OR Apache-2.0 | no |
| regex-syntax | 0.8.12 | MIT OR Apache-2.0 | yes |
| renderdoc-sys | 1.1.0 | MIT OR Apache-2.0 | yes |
| rfd | 0.17.2 | MIT | yes |
| rgb | 0.8.53 | MIT | no |
| rhai | 1.27.0 | MIT OR Apache-2.0 | yes |
| rhai_codegen | 3.3.0 | MIT OR Apache-2.0 | yes |
| ring | 0.17.14 | Apache-2.0 AND ISC | no |
| roaring | 0.11.5 | MIT OR Apache-2.0 | no |
| rustc-demangle | 0.1.28 | MIT/Apache-2.0 | yes |
| rustc-hash | 1.1.0 | Apache-2.0/MIT | yes |
| rustc-hash | 2.1.5 | Apache-2.0 OR MIT | yes |
| rustc_apfloat | 0.2.3+llvm-462a31f5a5ab | Apache-2.0 WITH LLVM-exception | yes |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 | yes |
| rustc_version_runtime | 0.3.0 | MIT | no |
| rustix | 0.38.44 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | no |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | no |
| rustls | 0.23.49 | Apache-2.0 OR ISC OR MIT | no |
| rustls-pki-types | 1.16.0 | MIT OR Apache-2.0 | yes |
| rustls-webpki | 0.103.17 | ISC | no |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | yes |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 | no |
| safetensors | 0.3.3 | Apache-2.0 | no |
| safetensors | 0.8.0 | Apache-2.0 | yes |
| same-file | 1.0.6 | Unlicense/MIT | no |
| sanitize-filename | 0.6.0 | MIT | yes |
| schannel | 0.1.31 | MIT | yes |
| scoped-tls | 1.0.1 | MIT/Apache-2.0 | no |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | yes |
| security-framework | 3.7.0 | MIT OR Apache-2.0 | no |
| security-framework-sys | 2.17.0 | MIT OR Apache-2.0 | no |
| self_cell | 1.3.0 | Apache-2.0 OR GPL-2.0-only | yes |
| semver | 1.0.28 | MIT OR Apache-2.0 | yes |
| send_wrapper | 0.6.0 | MIT/Apache-2.0 | no |
| seq-macro | 0.3.6 | MIT OR Apache-2.0 | yes |
| serde | 1.0.230 | MIT OR Apache-2.0 | yes |
| serde_bytes | 0.11.19 | MIT OR Apache-2.0 | yes |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | yes |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | yes |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | yes |
| serde_repr | 0.1.21 | MIT OR Apache-2.0 | no |
| serde_spanned | 1.1.3 | MIT OR Apache-2.0 | yes |
| sha1 | 0.10.7 | MIT OR Apache-2.0 | no |
| sha1 | 0.11.0 | MIT OR Apache-2.0 | yes |
| sha1_smol | 1.0.1 | BSD-3-Clause | no |
| sha2 | 0.10.9 | MIT OR Apache-2.0 | yes |
| sharded-slab | 0.1.7 | MIT | no |
| shlex | 1.3.0 | MIT OR Apache-2.0 | no |
| shlex | 2.0.1 | MIT OR Apache-2.0 | no |
| shuttle | 0.8.1 | Apache-2.0 | no |
| signal-hook-registry | 1.4.9 | MIT OR Apache-2.0 | no |
| simd-adler32 | 0.3.10 | MIT | yes |
| simd_cesu8 | 1.2.0 | Apache-2.0 OR MIT | no |
| simd_helpers | 0.1.1 | MIT | no |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | no |
| simsimd | 6.5.16 | Apache-2.0 | no |
| siphasher | 1.0.5 | MIT OR Apache-2.0 | no |
| skrifa | 0.44.0 | MIT OR Apache-2.0 | yes |
| slab | 0.4.12 | MIT | yes |
| slotmap | 1.1.1 | Zlib | yes |
| smallvec | 1.16.6 | MIT OR Apache-2.0 | yes |
| smartstring | 1.0.1 | MPL-2.0+ | yes |
| smithay-client-toolkit | 0.19.2 | MIT | no |
| smithay-client-toolkit | 0.20.0 | MIT | no |
| smithay-clipboard | 0.7.3 | MIT | no |
| smol_str | 0.2.2 | MIT OR Apache-2.0 | yes |
| softaes | 0.1.8 | MIT | no |
| spin | 0.12.3 | MIT | yes |
| spirv | 0.4.0+sdk-1.4.341.0 | Apache-2.0 | yes |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | no |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 | yes |
| strsim | 0.11.1 | MIT | yes |
| strum | 0.26.3 | MIT | no |
| strum_macros | 0.26.4 | MIT | no |
| subtle | 2.6.1 | BSD-3-Clause | no |
| symlink | 0.1.0 | MIT/Apache-2.0 | no |
| syn | 2.0.119 | MIT OR Apache-2.0 | yes |
| syn | 3.0.10 | MIT OR Apache-2.0 | yes |
| synstructure | 0.14.0 | MIT | no |
| sysctl | 0.6.0 | MIT | no |
| sysinfo | 0.39.6 | MIT | no |
| tap | 1.0.1 | MIT | no |
| tar | 0.4.47 | MIT OR Apache-2.0 | no |
| target-features | 0.1.6 | MIT OR Apache-2.0 | no |
| tch | 0.22.0 | MIT/Apache-2.0 | no |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | yes |
| termcolor | 1.4.1 | Unlicense OR MIT | no |
| text_placeholder | 0.5.1 | MIT | yes |
| textdistance | 1.1.2 | MIT | no |
| thin-vec | 0.2.21 | MIT OR Apache-2.0 | yes |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | no |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | yes |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | no |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | yes |
| thread_local | 1.1.10 | MIT OR Apache-2.0 | no |
| tiff | 0.11.3 | MIT | no |
| time | 0.3.55 | MIT OR Apache-2.0 | no |
| time-core | 0.1.9 | MIT OR Apache-2.0 | no |
| time-macros | 0.2.32 | MIT OR Apache-2.0 | no |
| tiny-keccak | 2.0.2 | CC0-1.0 | yes |
| tinystr | 0.8.5 | Unicode-3.0 | no |
| tokio | 1.54.1 | MIT | no |
| toml | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | yes |
| toml_datetime | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | yes |
| toml_edit | 0.25.18+spec-1.1.0 | MIT OR Apache-2.0 | no |
| toml_parser | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 | yes |
| toml_writer | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | yes |
| torch-sys | 0.22.0 | MIT/Apache-2.0 | no |
| tracel-llvm-bundler | 23.1.0-4 | MIT OR Apache-2.0 | no |
| tracel-rspirv | 0.16.1+sdk-1.4.357.0 | Apache-2.0 | no |
| tracing | 0.1.45 | MIT | yes |
| tracing-appender | 0.2.6 | MIT | no |
| tracing-attributes | 0.1.32 | MIT | yes |
| tracing-core | 0.1.37 | MIT | yes |
| tracing-log | 0.2.0 | MIT | no |
| tracing-subscriber | 0.3.24 | MIT | no |
| tree_magic_mini | 3.2.2 | MIT | no |
| triple_arena | 0.15.2 | MIT OR Apache-2.0 | yes |
| tungstenite | 0.30.0 | MIT OR Apache-2.0 | yes |
| turso | 0.8.4 | MIT | no |
| turso_core | 0.8.4 | MIT | no |
| turso_ext | 0.8.4 | MIT | no |
| turso_macros | 0.8.4 | MIT | no |
| turso_parser | 0.8.4 | MIT | no |
| turso_sdk_kit | 0.8.4 | MIT | no |
| turso_sdk_kit_macros | 0.8.4 | MIT | no |
| turso_sync_engine | 0.8.4 | MIT | no |
| turso_sync_sdk_kit | 0.8.4 | MIT | no |
| twox-hash | 2.1.5 | MIT | no |
| tynm | 0.2.0 | MIT OR Apache-2.0 | yes |
| type-map | 0.5.1 | MIT/Apache-2.0 | yes |
| typenum | 1.20.1 | MIT OR Apache-2.0 | yes |
| uds_windows | 1.2.1 | MIT | no |
| uncased | 0.9.10 | MIT OR Apache-2.0 | no |
| unicode-general-category | 1.1.0 | Apache-2.0 | yes |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | yes |
| unicode-normalization-alignments | 0.1.12 | MIT/Apache-2.0 | yes |
| unicode-properties | 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 | yes |
| unicode-segmentation | 1.14.0 | MIT OR Apache-2.0 | yes |
| unicode-width | 0.1.14 | MIT OR Apache-2.0 | no |
| unicode-width | 0.2.3 | MIT OR Apache-2.0 | yes |
| unicode-xid | 0.2.6 | MIT OR Apache-2.0 | yes |
| universal-hash | 0.5.1 | MIT OR Apache-2.0 | no |
| unsynn | 0.3.0 | MIT OR Apache-2.0 | yes |
| untrusted | 0.9.0 | ISC | no |
| ureq | 2.12.1 | MIT OR Apache-2.0 | no |
| ureq | 3.6.0 | MIT OR Apache-2.0 | yes |
| ureq-proto | 0.7.2 | MIT OR Apache-2.0 | yes |
| url | 2.5.9 | MIT OR Apache-2.0 | no |
| utf16_iter | 1.1.0 | Apache-2.0 OR MIT | no |
| utf8-chars | 3.0.7 | MIT OR Apache-2.0 | yes |
| utf8-zero | 0.8.1 | MIT OR Apache-2.0 | yes |
| utf8_iter | 1.1.0 | Apache-2.0 OR MIT | no |
| utf_types | 1.0.0 | Apache-2.0 OR MIT | no |
| uuid | 1.29.3 | Apache-2.0 OR MIT | yes |
| v_frame | 0.3.9 | BSD-2-Clause | no |
| valuable | 0.1.1 | MIT | no |
| variadics_please | 2.0.0 | MIT OR Apache-2.0 | yes |
| vcpkg | 0.2.15 | MIT/Apache-2.0 | no |
| vello_common | 0.2.0 | Apache-2.0 OR MIT | yes |
| vello_cpu | 0.2.0 | Apache-2.0 OR MIT | yes |
| version_check | 0.9.5 | MIT/Apache-2.0 | yes |
| void | 1.0.2 | MIT | no |
| walkdir | 2.5.1 | Unlicense/MIT | no |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | no |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | no |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 | yes |
| wasm-bindgen-futures | 0.4.80 | MIT OR Apache-2.0 | no |
| wasm-bindgen-macro | 0.2.130 | MIT OR Apache-2.0 | yes |
| wasm-bindgen-macro-support | 0.2.130 | MIT OR Apache-2.0 | yes |
| wasm-bindgen-shared | 0.2.130 | MIT OR Apache-2.0 | yes |
| wayland-backend | 0.3.17 | MIT | no |
| wayland-client | 0.31.15 | MIT | no |
| wayland-csd-frame | 0.3.0 | MIT | no |
| wayland-cursor | 0.31.14 | MIT | no |
| wayland-protocols | 0.32.13 | MIT | no |
| wayland-protocols-experimental | 20250721.0.1 | MIT | no |
| wayland-protocols-misc | 0.3.12 | MIT | no |
| wayland-protocols-plasma | 0.3.12 | MIT | no |
| wayland-protocols-wlr | 0.3.12 | MIT | no |
| wayland-scanner | 0.31.11 | MIT | no |
| wayland-sys | 0.31.11 | MIT | no |
| web-sys | 0.3.107 | MIT OR Apache-2.0 | no |
| web-time | 1.1.0 | MIT OR Apache-2.0 | yes |
| webpki-roots | 0.26.11 | CDLA-Permissive-2.0 | no |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 | no |
| weezl | 0.1.12 | MIT OR Apache-2.0 | no |
| wgpu | 30.0.2 | MIT OR Apache-2.0 | yes |
| wgpu-core | 30.0.2 | MIT OR Apache-2.0 | yes |
| wgpu-core-deps-apple | 30.0.2 | MIT OR Apache-2.0 | no |
| wgpu-core-deps-emscripten | 30.0.2 | MIT OR Apache-2.0 | no |
| wgpu-core-deps-wasm | 30.0.2 | MIT OR Apache-2.0 | no |
| wgpu-core-deps-windows-linux-android | 30.0.2 | MIT OR Apache-2.0 | yes |
| wgpu-hal | 30.0.2 | MIT OR Apache-2.0 | yes |
| wgpu-naga-bridge | 30.0.2 | MIT OR Apache-2.0 | yes |
| wgpu-types | 30.0.2 | MIT OR Apache-2.0 | yes |
| which | 4.4.2 | MIT | no |
| wide | 1.8.0 | Zlib OR Apache-2.0 OR MIT | yes |
| winapi | 0.3.9 | MIT/Apache-2.0 | yes |
| winapi-i686-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 | no |
| winapi-util | 0.1.11 | Unlicense OR MIT | yes |
| winapi-x86_64-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 | yes |
| windows | 0.62.2 | MIT OR Apache-2.0 | yes |
| windows-collections | 0.3.2 | MIT OR Apache-2.0 | yes |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | yes |
| windows-future | 0.3.2 | MIT OR Apache-2.0 | yes |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | yes |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | yes |
| windows-link | 0.101.0 | MIT OR Apache-2.0 | no |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | yes |
| windows-native-keyring-store | 1.1.0 | MIT OR Apache-2.0 | yes |
| windows-numerics | 0.3.1 | MIT OR Apache-2.0 | yes |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | yes |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | yes |
| windows-sys | 0.101.0 | MIT OR Apache-2.0 | no |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 | yes |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | no |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | yes |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | yes |
| windows-threading | 0.2.1 | MIT OR Apache-2.0 | yes |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | no |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 | no |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 | no |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 | no |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 | no |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 | yes |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | no |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | no |
| winit | 0.30.13 | Apache-2.0 | yes |
| winnow | 1.0.5 | MIT | yes |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | no |
| wl-clipboard-rs | 0.9.3 | MIT/Apache-2.0 | no |
| wrapcenum-derive | 0.4.1 | MIT/Apache-2.0 | no |
| write16 | 1.0.0 | Apache-2.0 OR MIT | no |
| writeable | 0.6.4 | Unicode-3.0 | no |
| wyz | 0.5.1 | MIT | no |
| x11-dl | 2.21.0 | MIT | no |
| x11rb | 0.13.2 | MIT OR Apache-2.0 | no |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 | no |
| xattr | 1.7.0 | MIT OR Apache-2.0 | no |
| xcursor | 0.3.11 | MIT | no |
| xkbcommon-dl | 0.4.2 | MIT | no |
| xkeysym | 0.2.1 | MIT OR Apache-2.0 OR Zlib | no |
| xml-rs | 0.8.29 | MIT | yes |
| xxhash-rust | 0.8.21 | BSL-1.0 | yes |
| y4m | 0.8.0 | MIT | no |
| yoke | 0.8.4 | Unicode-3.0 | no |
| yoke-derive | 0.8.4 | Unicode-3.0 | no |
| zbus | 5.19.0 | MIT | no |
| zbus-lockstep | 0.5.2 | MIT | no |
| zbus-lockstep-macros | 0.5.2 | MIT | no |
| zbus_macros | 5.19.0 | MIT | no |
| zbus_names | 4.3.5 | MIT | no |
| zbus_xml | 5.2.1 | MIT | no |
| zcheapstr | 1.4.0 | MIT | no |
| zerocopy | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | yes |
| zerocopy-derive | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | yes |
| zerofrom | 0.1.8 | Unicode-3.0 | no |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | no |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | yes |
| zerotrie | 0.2.5 | Unicode-3.0 | no |
| zerovec | 0.11.9 | Unicode-3.0 | no |
| zerovec-derive | 0.11.7 | Unicode-3.0 | no |
| zip | 0.6.6 | MIT | no |
| zlib-rs | 0.6.10 | Zlib | no |
| zmij | 1.0.23 | MIT | yes |
| zstd | 0.11.2+zstd.1.5.2 | MIT | no |
| zstd-safe | 5.0.2+zstd.1.5.2 | MIT/Apache-2.0 | no |
| zstd-sys | 2.2.0+zstd.1.6.0 | BSD-3-Clause AND BSD-2-Clause | no |
| zune-core | 0.5.5 | MIT OR Apache-2.0 OR Zlib | no |
| zune-inflate | 0.2.55 | MIT OR Apache-2.0 OR Zlib | no |
| zune-jpeg | 0.5.17 | MIT OR Apache-2.0 OR Zlib | no |
| zvariant | 5.15.1 | MIT | no |
| zvariant_derive | 5.15.1 | MIT | no |
| zvariant_utils | 4.2.0 | MIT | no |

Number of packages per licence statement (879 packages in total, 374 of them in the Windows programs):

| Packages | In the Windows programs | Licence statement |
|---|---|---|
| 423 | 225 | MIT OR Apache-2.0 |
| 198 | 52 | MIT |
| 59 | 32 | Apache-2.0 OR MIT |
| 44 | 11 | MIT/Apache-2.0 |
| 30 | 15 | Apache-2.0 |
| 24 | 0 | Unicode-3.0 |
| 14 | 3 | Zlib OR Apache-2.0 OR MIT |
| 7 | 3 | MIT OR Apache-2.0 OR Zlib |
| 7 | 0 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| 7 | 0 | BSD-3-Clause |
| 6 | 5 | Unlicense OR MIT |
| 4 | 3 | Zlib |
| 4 | 2 | MPL-2.0 |
| 4 | 1 | Apache-2.0/MIT |
| 4 | 1 | ISC |
| 3 | 3 | BSL-1.0 |
| 3 | 0 | BSD-2-Clause |
| 2 | 2 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| 2 | 2 | BSD-2-Clause OR Apache-2.0 OR MIT |
| 2 | 2 | BSD-3-Clause OR Apache-2.0 |
| 2 | 2 | MIT OR Zlib OR Apache-2.0 |
| 2 | 1 | CC0-1.0 |
| 2 | 1 | MIT / Apache-2.0 |
| 2 | 1 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| 2 | 0 | BSD-3-Clause OR MIT OR Apache-2.0 |
| 2 | 0 | CDLA-Permissive-2.0 |
| 2 | 0 | Unlicense/MIT |
| 1 | 1 | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 |
| 1 | 1 | 0BSD OR MIT OR Apache-2.0 |
| 1 | 1 | Apache-2.0 / MIT |
| 1 | 1 | Apache-2.0 AND MIT |
| 1 | 1 | Apache-2.0 OR GPL-2.0-only |
| 1 | 1 | Apache-2.0 WITH LLVM-exception |
| 1 | 1 | MPL-2.0+ |
| 1 | 0 | (MIT OR Apache-2.0) AND NCSA |
| 1 | 0 | Apache-2.0 AND ISC |
| 1 | 0 | Apache-2.0 OR BSL-1.0 |
| 1 | 0 | Apache-2.0 OR ISC OR MIT |
| 1 | 0 | Apache-2.0 OR MIT OR Unlicense |
| 1 | 0 | BSD-3-Clause AND BSD-2-Clause |
| 1 | 0 | CC0-1.0 OR Apache-2.0 |
| 1 | 0 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| 1 | 0 | ISC AND (Apache-2.0 OR ISC) |
| 1 | 0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) |
| 1 | 0 | license-file: LICENSE |
<!-- publish-check: rust-packages end -->
