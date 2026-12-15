let env = {
    path: ["/usr/local/bin"]
};

println(env);

let env = {
    path: push(env.path, "/usr/bin")
};

println(env);

if 1 + 2 * 3 == 7 then
    println("finally operator precedence works!")
else
    println("shit!");

if (1 + 2) * 3 == 9 then 
    println("this isn't javascript!") 
else 
    println("oh no this is javascript!");


let double = fn(x) -> x + x;

filter([
        {name: "Vinayak", age: 33},
        {name: "Sam", age: 32},
        {name: "Wendy", age: 29}
    ], 
    fn(x) -> double(x.age) > double(30)
    );

let fib = fn(n) -> if n <= 1 then n else fib(n - 1) + fib(n - 2);

fib(6);