#!/bin/bash
# real-projects.sh <dir>: real projects, built by whatever real tools are installed. The tests search them.
cd "$1" || exit 1
# Caches of their own: these tools share files between projects, and the tests change some.
export BUN_INSTALL_CACHE_DIR=$PWD/.caches/bun npm_config_store_dir=$PWD/.caches/pnpm UV_CACHE_DIR=$PWD/.caches/uv; mkdir -p .caches
g(){ (cd $1 && git init -q && git add -A && git -c user.name=T -c user.email=t@example.invalid commit -qm x); }
has(){ command -v $1 >/dev/null; }
rust(){ mkdir -p rust/src rust/assets && cd rust && printf '[package]\nname="rusty"\nversion="0.1.0"\nedition="2021"\nbuild="build.rs"\n[dependencies]\nserde={version="1",features=["derive"]}\nserde_json="1"\n' > Cargo.toml && echo 'fn main(){ std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("made.txt"),"x").unwrap(); }' > build.rs && echo '/// Doc
pub fn f(){} fn main(){println!("{}",serde_json::json!({"a":1}));}
#[test] fn t(){}' > src/main.rs && echo target > .gitignore && cargo build -q && cargo build -q --release && cargo test -q && cargo doc -q && cargo package -q --allow-dirty --no-verify; }
node_(){ mkdir -p $1 && cd $1 && echo '{"name":"n","version":"1.0.0","dependencies":{"express":"4","typescript":"5","esbuild":"0.25","@types/node":"22","lodash":"4"}}' > package.json && echo node_modules > .gitignore; }
npm_(){ node_ npm && npm install --silent --no-audit --no-fund; }
yarn_(){ node_ yarn && yarn install --silent; }
pnpm_(){ node_ pnpm && pnpm install --silent --ignore-scripts; }
bun_(){ node_ bun && bun install --silent; }
pip_(){ mkdir -p pip && cd pip && echo .venv > .gitignore && echo 'requests' > requirements.txt && python3 -m venv .venv && V=.venv/bin && { [ -d $V ] || V=.venv/Scripts; } && $V/python -m pip install -q requests flask numpy ipython && $V/python -c 'import requests, flask, numpy' ; }
uv_(){ mkdir -p uv && cd uv && printf '[project]\nname="u"\nversion="0.1.0"\nrequires-python=">=3.10"\ndependencies=["httpx","rich","pandas"]\n' > pyproject.toml && echo .venv > .gitignore && uv sync -q && .venv/bin/python -c 'import httpx, pandas'; }
mvn_(){ mkdir -p maven/src/main/java/a maven/src/main/resources maven/src/test/java/a && cd maven && echo target > .gitignore && echo hi > src/main/resources/words.txt && echo 'package a; public class A { public static void main(String[] x){} }' > src/main/java/a/A.java && echo 'package a; import org.junit.jupiter.api.Test; class ATest { @Test void t(){} }' > src/test/java/a/ATest.java && cat > pom.xml <<X
<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion><groupId>a</groupId><artifactId>a</artifactId><version>1</version><properties><maven.compiler.release>17</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties><dependencies><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency></dependencies></project>
X
mvn -q -B package; }
gradle_(){ mkdir -p gradle/src/main/java/a gradle/src/main/resources && cd gradle && printf 'build\n.gradle\n' > .gitignore && echo 'rootProject.name="a"' > settings.gradle && echo hi > src/main/resources/words.txt && printf 'plugins { id "java"; id "application" }\napplication { mainClass = "a.A" }\n' > build.gradle && echo 'package a; public class A { public static void main(String[] x){} }' > src/main/java/a/A.java && gradle -q --no-daemon build javadoc distZip installDist; }
next_(){ mkdir -p next/app next/public && cd next && echo '{"name":"nx","private":true,"dependencies":{"next":"15","react":"19","react-dom":"19"}}' > package.json && printf 'node_modules\n.next\n' > .gitignore && echo 'export default function L({children}){return <html><body>{children}</body></html>}' > app/layout.js && echo 'export default function P(){return <p>hi</p>}' > app/page.js && npm install --silent --no-audit --no-fund && NEXT_TELEMETRY_DISABLED=1 npx next build >/dev/null; }
dotnet_(){ mkdir -p dotnet && cd dotnet && dotnet new console -n App -o . >/dev/null && printf 'bin\nobj\n' > .gitignore && echo '{}' > appsettings.json && sed -i.bak 's#</Project>#<ItemGroup><PackageReference Include="Newtonsoft.Json" Version="13.0.3" /><None Update="appsettings.json" CopyToOutputDirectory="Always" /></ItemGroup></Project>#' App.csproj && rm -f *.bak && dotnet build -v q >/dev/null && dotnet publish -c Release -v q >/dev/null; }
swift_(){ mkdir -p swiftpkg && cd swiftpkg && swift package init --type executable --name Tool >/dev/null && sed -i.bak 's/targets: \[/dependencies: [.package(url: "https:\/\/github.com\/apple\/swift-argument-parser", from: "1.5.0")], targets: [/' Package.swift && rm -f *.bak && echo .build > .gitignore && swift build >/dev/null 2>&1; }
one(){ [[ -z "$ONLY" || " $ONLY " == *" $1 "* ]] || return 0; local s=$(date +%s); if ( $1 ) >>$1.log 2>&1; then echo "$2: built in $(( $(date +%s)-s )) s"; else echo "$2: FAILED"; tail -3 $1.log; fi; }
has cargo && one rust rust & has npm && one npm_ npm & has yarn && one yarn_ yarn & has pnpm && one pnpm_ pnpm & has bun && one bun_ bun & python3 -c 'import venv' 2>/dev/null && one pip_ pip & has uv && one uv_ uv & has mvn && one mvn_ maven & has gradle && one gradle_ gradle & has npm && one next_ next & has dotnet && one dotnet_ dotnet & has swift && one swift_ swiftpkg & wait
for d in */; do g $d; done
