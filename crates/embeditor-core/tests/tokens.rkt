#lang racket/base
;; What DrRacket's own lexer makes of some programs, for `tokens.rs` to compare
;; with ours. Writes a line of JSON for each: its text and its tokens.
;;
;;   racket tokens.rkt random SEED COUNT > samples/tokens.jsonl
;;   racket tokens.rkt files < LIST-OF-FILES > SOMEWHERE
;;
;; `samples/tokens.jsonl` was made with seed 1 and count 2000. For more:
;;   EMBEDITOR_TOKENS=SOMEWHERE cargo test -p embeditor-core --test tokens

(require json racket/file racket/list racket/port racket/string syntax-color/racket-lexer)

(define (embed? c) (char>=? c #\U100000))

;; Embeds are to us as images are to DrRacket: not chars.
(define (open text)
  (define-values (in out) (make-pipe-with-specials))
  (port-count-lines! in)
  (for ([c (in-string text)])
    (if (embed? c) (write-special 'image out) (write-char c out)))
  (close-output-port out)
  in)

(define (tokens text)
  (define in (open text))
  (let loop ([mode #f] [found '()])
    (define-values (lexeme attribs paren start end backup next)
      (racket-lexer* in 0 mode))
    (define type (if (hash? attribs) (hash-ref attribs 'type) attribs))
    (define ignored? (and (hash? attribs) (hash-ref attribs 'comment? #f)))
    (case type
      [(eof) (reverse found)]
      [(white-space no-color) (loop next found)]
      [else
       (loop next
             (cons (list (sub1 start) (sub1 end) (symbol->string type) ignored?) found))])))

(define (show text)
  (write-json (hasheq 'text text 'tokens (tokens text)))
  (newline))

;; Pieces that matter to the lexer, more likely to go wrong together than
;; random letters.
(define pieces
  (append
   (map string (string->list "\"\"\"\\\\||##;'`,@.+-/()[]{}\n\n   abdefilnostux0123789é\u00a0λ☃"))
   (list (string #\U100000) (string #\U100001))
   '("#t" "#f" "#true" "#false" "#T" "#\\" "#\\space" "#\\newline" "#\\u41" "#\\x" "#\\12" "#\\377"
     "#\\nul" "#;" "#;" "#;(" "#|" "|#" "#|" "|#" "#lang " "#lang racket" "#lang racket/base " "#!" "#!/"
     "#! " "#!r" "#<<" "#<<E\n" "\nE\n" "\nE" "#px" "#rx" "#px\"" "#rx#\"" "#\"" "\\x4" "\\u3bb" "\\U1F" "\\n"
     "\\q" "\\\n" "\\8" "\\7" "#:" "#:key" "#%app" "#%" "#'" "#`" "#," "#,@" "#&" "#cs" "#CI" "#0=" "#0#" "#12"
     "#(" "#3(" "#s(" "#hash(" "#hasheq[" "#hasheqv{" "#hashalw(" "#hash" "#s" "#fl(" "define" "cond" "..."
     "1/2" "1.5" ".5" "1." "1e3" "1.5e-3" "1#.#" "#e1.5" "#i" "#x" "#xFF" "#b101" "#o17" "#d" "#x#e1" "#e#x1s2"
     "+inf.0" "-nan.0" "+inf.f" "+inf.t" "1t3" "+i" "-i" "1+2i" "1@2" "+inf.0i" "1/2+3/4i" "; note" ";" "; it's \"\n")))

(define (random-text)
  (string-append*
   (for/list ([_ (in-range (add1 (random 12)))])
     (list-ref pieces (random (length pieces))))))

(define arguments (vector->list (current-command-line-arguments)))
(case (first arguments)
  [("random")
   (random-seed (string->number (second arguments)))
   (for ([_ (in-range (string->number (third arguments)))])
     (show (random-text)))]
  [("files")
   (for ([path (in-lines)])
     (define bytes (file->bytes path))
     ;; Racket's positions count "\r\n" as one.
     (unless (or (regexp-match? #rx#"\r" bytes) (regexp-match? #rx#"WXME" bytes))
       (define text (bytes->string/utf-8 bytes #\?))
       (unless (for/or ([c (in-string text)]) (embed? c)) (show text))))])
