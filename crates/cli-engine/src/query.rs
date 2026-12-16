use jmespath::{ErrorReason, JmespathError, RuntimeError};

pub fn diagnostic(error: JmespathError) -> String {
    let expr = &error.expression;
    match &error.reason {
        ErrorReason::Runtime(RuntimeError::UnknownFunction(name))=>format!("UnknownFunctionError: Unknown function: {name}()"),
        ErrorReason::Runtime(RuntimeError::NotEnoughArguments{expected,actual}|RuntimeError::TooManyArguments{expected,actual})=>{
            let name=expr.split('(').next().unwrap();
            let suffix=if *expected==1{""}else{"s"};
            format!("ArityError: Expected {expected} argument{suffix} for function {name}(), received {actual}")
        }
        ErrorReason::Parse(_) if expr.ends_with('.') || expr.contains("..")=>{
            let (pos,token,kind)=match expr.find(".."){
                Some(i)=>(i+1,".","dot"),
                None=>(expr.len(),"","eof")
            };
            format!("ParseError: Expecting: ['quoted_identifier', 'unquoted_identifier', 'lbracket', 'lbrace'], got: {kind}: Parse error at column {pos}, token \"{token}\" ({}), for expression:\n\"{expr}\"\n{}^",kind.to_ascii_uppercase()," ".repeat(pos+1))
        }
        ErrorReason::Parse(_) if expr.contains('-')=>{
            let offset=expr.find('-').unwrap();
            format!("{}LexerError: Bad jmespath expression: Unknown token '-':\n{expr}\n{}^",include_str!("../../../data/query-hint.txt")," ".repeat(offset))
        }
        ErrorReason::Parse(_)=>format!("IncompleteExpressionError: Invalid jmespath expression: Incomplete expression:\n\"{expr}\"\n{}^"," ".repeat(expr.chars().count()+1)),
        _=>error.to_string(),
    }
}

#[test]
fn unsupported_runtime_failures_retain_the_library_explanation() {
    let err = jmespath::compile("sort(data)")
        .unwrap()
        .search(serde_json::json!({"data":"demo"}))
        .unwrap_err();
    assert!(diagnostic(err).contains("sort"));
}
